//! The rule that admits or refuses a request, given the budget, a reading of the machine and the
//! permits held. It reads nothing itself, so every case is tested with plain values.

use crate::{Class, Cost, Footprint, Observed, Pressure, Reading, Record, Request, ResolvedBudget};
use std::collections::BTreeMap;

/// The table of refusal reasons: one row per reason a caller can act on. It generates the enum, its
/// list and its codes, so a reason without a code does not compile.
macro_rules! reasons {
    ($( $(#[$doc:meta])* $variant:ident => $code:literal, $text:literal; )*) => {
        /// Why a request was refused. A caller matches the reason, or its [`Reason::code`].
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Reason {
            $( $(#[$doc])* $variant, )*
        }

        impl Reason {
            /// Every reason, in the order the rule checks them.
            pub const ALL: &'static [Reason] = &[$(Reason::$variant),*];

            /// The reason's constant code, such as `memory_budget`. It does not change.
            pub fn code(self) -> &'static str {
                match self {
                    $( Reason::$variant => $code, )*
                }
            }

            /// What the reason means, for people.
            pub fn describe(self) -> &'static str {
                match self {
                    $( Reason::$variant => $text, )*
                }
            }
        }
    };
}

reasons! {
    /// The request alone is larger than the whole budget. It can never be admitted as it is.
    TooLarge => "too_large", "the request alone is larger than the whole budget";
    /// The system is short of memory: under warn, speculative work is refused; under critical, all
    /// work is.
    MemoryPressure => "memory_pressure", "the system is under memory pressure";
    /// The disk would have less free space than the disk reserve.
    DiskSpace => "disk_space", "the disk would keep less free space than the disk reserve";
    /// The memory budget would be exceeded.
    MemoryBudget => "memory_budget", "the memory budget would be exceeded";
    /// The disk budget would be exceeded.
    DiskBudget => "disk_budget", "the disk budget would be exceeded";
    /// Speculative work would use the reserve, which is kept for real work.
    Reserve => "reserve", "speculative work would use the reserve kept for real work";
}

/// A refused request: why, and what to drop first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// Why.
    pub reason: Reason,
    /// The permits whose release would let the request in, newest first: the fewest permits of a
    /// lower class, so speculation goes before real work and never displaces anything. Under critical
    /// memory pressure, every speculative permit. Empty when dropping permits would not help.
    pub to_drop: Vec<Record>,
}

impl Refusal {
    fn bare(reason: Reason) -> Refusal {
        Refusal {
            reason,
            to_drop: Vec::new(),
        }
    }
}

/// What every permit together holds.
pub(crate) fn total(live: &[Observed], volume: Option<u64>) -> Cost {
    live.iter().fold(Cost::ZERO, |sum, permit| {
        sum.saturating_add(permit.record.cost_on(volume))
    })
}

#[derive(Default)]
struct Usage {
    reserved: crate::units::Reservation,
    measured: Option<crate::units::Resident>,
    includes_consumer: bool,
}

/// Recompute each holder's floor after any proposed releases. The caller's report can
/// overlap the excess of its own holders, never that of an unrelated process.
pub(crate) fn used(
    live: &[Observed],
    dropped: &[usize],
    request: &Request,
    volume: Option<u64>,
) -> Cost {
    let (mut others, mut own) = (Cost::ZERO, Cost::ZERO);
    let mut holders = BTreeMap::<u32, Usage>::new();
    for (index, permit) in live.iter().enumerate() {
        if dropped.contains(&index) {
            continue;
        }
        let record = &permit.record;
        let holder = holders.entry(record.holder.pid()).or_default();
        holder.reserved.0 = holder.reserved.0.saturating_add(record.cost.memory);
        if let Footprint::Bytes(bytes) = permit.footprint {
            holder.measured = holder.measured.max(Some(crate::units::Resident(bytes)));
        }
        let cost = record.cost_on(volume);
        if record.consumer == request.consumer {
            holder.includes_consumer = true;
            own = own.saturating_add(cost);
        } else {
            others = others.saturating_add(cost);
        }
    }
    for holder in holders.values() {
        let excess = holder.reserved.excess(holder.measured);
        let charge = if holder.includes_consumer {
            &mut own
        } else {
            &mut others
        };
        charge.memory = charge.memory.saturating_add(excess);
    }
    others.saturating_add(own.max(request.now))
}

/// The indexes of `live` that a request of `class` may displace, newest first.
fn lower_class_newest_first(live: &[Observed], class: Class) -> Vec<usize> {
    let mut found: Vec<usize> = (0..live.len())
        .filter(|&index| live[index].record.class < class)
        .collect();
    found.sort_by_key(|&index| std::cmp::Reverse(live[index].record.seq));
    found
}

/// Admits a request whose permit would hold `cost`, or says why not. The checks, in order: the
/// request alone against the whole budget; memory pressure; the free disk less its reserve; the
/// memory and the disk budget; for speculation, the budget less its reserve.
pub(crate) fn decide(
    request: &Request,
    cost: Cost,
    budget: &ResolvedBudget,
    reading: &Reading,
    live: &[Observed],
) -> Result<(), Refusal> {
    let whole = Cost::new(budget.memory, budget.disk);
    if !cost.fits(whole) {
        return Err(Refusal::bare(Reason::TooLarge));
    }
    match (reading.pressure, request.class) {
        (Pressure::Critical, _) => {
            let to_drop = lower_class_newest_first(live, Class::Real)
                .into_iter()
                .map(|index| live[index].record.clone())
                .collect();
            return Err(Refusal {
                reason: Reason::MemoryPressure,
                to_drop,
            });
        }
        (Pressure::Warn, Class::Speculative) => return Err(Refusal::bare(Reason::MemoryPressure)),
        _ => {}
    }
    // Releasing a permit does not give back disk its work has written, so nothing is named to drop.
    if cost.disk > reading.disk_available.saturating_sub(budget.disk_reserve) {
        return Err(Refusal::bare(Reason::DiskSpace));
    }
    let limit = limit(request.class, budget);
    let fits = |dropped: &[usize]| {
        used(live, dropped, request, reading.volume).shortfall(cost, limit) == Cost::ZERO
    };
    if fits(&[]) {
        return Ok(());
    }
    let committed = used(live, &[], request, reading.volume);
    let deficit = committed.shortfall(cost, whole);
    let reason = if deficit.memory > 0 {
        Reason::MemoryBudget
    } else if deficit.disk > 0 {
        Reason::DiskBudget
    } else {
        Reason::Reserve
    };
    let mut dropped = Vec::new();
    let gap = committed.shortfall(cost, limit);
    for index in lower_class_newest_first(live, request.class) {
        let held = live[index].record.cost_on(reading.volume);
        if (gap.disk == 0 || held.disk == 0) && (gap.memory == 0 || held.memory == 0) {
            continue;
        }
        dropped.push(index);
        if fits(&dropped) {
            let to_drop = dropped.iter().map(|&i| live[i].record.clone()).collect();
            return Err(Refusal { reason, to_drop });
        }
    }
    Err(Refusal::bare(reason))
}

pub(crate) fn limit(class: Class, budget: &ResolvedBudget) -> Cost {
    let whole = Cost::new(budget.memory, budget.disk);
    match class {
        Class::Real => whole,
        Class::Speculative => {
            whole.saturating_sub(Cost::new(budget.memory_reserve, budget.disk_reserve))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reason_codes_are_unique_lower_snake_case() {
        let mut codes: Vec<&str> = Reason::ALL.iter().map(|r| r.code()).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), Reason::ALL.len());
        for code in codes {
            assert!(
                code.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
                "{code}"
            );
        }
    }
}
