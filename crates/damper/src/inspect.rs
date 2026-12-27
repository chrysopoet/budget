//! Read-only permit accounting.
use crate::decide::{decide, limit, used};
use crate::{
    Budget, BudgetSpec, Cost, Entry, Error, Holder, Reading, Record, Refusal, Request, Selection,
    System,
};

/// Whether admission would keep this permit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Life {
    /// Holder confirmed.
    Live,
    /// Lock released or process gone.
    Ended,
    /// Lookup failed. Count this permit conservatively.
    Uncertain,
}

/// Memory attributed to the holder at inspection time.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Footprint {
    /// Bytes charged.
    Bytes(u64),
    /// System did not report memory.
    Unsupported,
    /// Process lookup failed.
    LookupFailed,
    /// Process no longer present.
    Missing,
    /// The PID now names a different process.
    Reused,
    /// The lock was released.
    Released,
}

/// One permit with its independent observations.
#[derive(Debug)]
pub struct Observed {
    /// Ledger record.
    pub record: Record,
    /// Holder status.
    pub life: Life,
    /// Memory reading.
    pub footprint: Footprint,
}

/// Sample each PID once per inspection or decision. Check the recorded start time
/// separately for every permit, even when two records share a PID.
pub(crate) fn observer(system: &impl System) -> impl FnMut(Entry) -> Observed + '_ {
    let mut processes = std::collections::BTreeMap::new();
    move |entry| {
        observe(entry, |pid| {
            processes
                .entry(pid)
                .or_insert_with(|| system.find_process(pid))
                .clone()
        })
    }
}

fn observe(
    entry: Entry,
    lookup: impl FnOnce(u32) -> Result<Option<crate::ProcessInfo>, Error>,
) -> Observed {
    let holder = entry.record.holder;
    let locked = matches!(holder, Holder::Lock { .. });
    let (life, footprint) = if locked && !entry.lock_held {
        (Life::Ended, Footprint::Released)
    } else {
        match lookup(holder.pid()) {
            Err(_) => (Life::Uncertain, Footprint::LookupFailed),
            Ok(None) => (Life::Ended, Footprint::Missing),
            Ok(Some(info)) if matches!(holder,Holder::Process{started,..} if started!=info.started) => {
                (Life::Ended, Footprint::Reused)
            }
            Ok(Some(info)) => (
                Life::Live,
                info.footprint
                    .map_or(Footprint::Unsupported, Footprint::Bytes),
            ),
        }
    };
    Observed {
        record: entry.record,
        life: if locked && entry.lock_held {
            Life::Live
        } else {
            life
        },
        footprint,
    }
}

/// Accounting before any cleanup.
#[derive(Debug, Default)]
pub struct Inspection {
    /// Permit observations.
    pub permits: Vec<Observed>,
    /// Confirmed cost.
    pub live: Cost,
    /// Reclaimable cost.
    pub ended: Cost,
    /// Additional cost counted on lookup failure.
    pub uncertain: Cost,
    /// Files with unknown cost.
    pub unreadable: Vec<String>,
}

impl Inspection {
    pub(crate) fn read(system: &impl System, selection: Selection) -> Self {
        let mut view = Self {
            unreadable: selection
                .unreadable
                .into_iter()
                .map(|(name, _)| name)
                .collect(),
            ..Self::default()
        };
        let mut observe = observer(system);
        for entry in selection.entries {
            let permit = observe(entry);
            let sum = match permit.life {
                Life::Live => &mut view.live,
                Life::Ended => &mut view.ended,
                Life::Uncertain => &mut view.uncertain,
            };
            *sum = sum.saturating_add(permit.record.cost);
            view.permits.push(permit);
        }
        view
    }
}

/// A point-in-time decision without a reservation.
#[derive(Debug)]
pub struct Preview {
    /// Settings after overrides.
    pub settings: BudgetSpec,
    /// Resolved bytes.
    pub budget: Budget,
    /// Pressure and free space.
    pub reading: Reading,
    /// Current effective usage including the caller's own report.
    pub committed: Cost,
    /// Cost of all requested units.
    pub additional: Cost,
    /// Deficit against the class limits.
    pub shortfall: Cost,
    /// Physical disk deficit after reserve, independent of permit release.
    pub disk_space_shortfall: u64,
    /// Effective usage after suggested releases, before the new request.
    pub after_release: Cost,
    /// Why the request would fail, including suggested releases.
    pub refusal: Option<Refusal>,
}

impl Preview {
    pub(crate) fn build(
        settings: BudgetSpec,
        reading: Reading,
        view: Inspection,
        request: &Request,
    ) -> Result<Self, Error> {
        if !view.unreadable.is_empty() {
            return Err(Error::InvalidRequest(
                "inspect and repair unreadable permits first".into(),
            ));
        }
        let additional = request.cost()?;
        let budget = settings.resolve(&reading)?;
        let live: Vec<_> = view
            .permits
            .into_iter()
            .filter(|p| p.life != Life::Ended)
            .collect();
        let refusal = decide(request, additional, &budget, &reading, &live).err();
        let committed = used(&live, &[], &request.consumer, request.now);
        let dropped: Vec<_> = live
            .iter()
            .enumerate()
            .filter_map(|(i, r)| {
                refusal
                    .as_ref()
                    .is_some_and(|f| f.to_drop.contains(&r.record))
                    .then_some(i)
            })
            .collect();
        let after_release = used(&live, &dropped, &request.consumer, request.now);
        let shortfall = committed
            .saturating_add(additional)
            .saturating_sub(limit(request.class, &budget));
        let disk_space_shortfall = additional
            .disk
            .saturating_sub(reading.disk_available.saturating_sub(budget.disk_reserve));
        Ok(Self {
            settings,
            budget,
            reading,
            committed,
            additional,
            shortfall,
            disk_space_shortfall,
            after_release,
            refusal,
        })
    }
}
