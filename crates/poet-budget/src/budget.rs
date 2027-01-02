//! The interface a caller uses: admit, release, list and clear, over a ledger and a system.

use std::fmt;
use std::time::Instant;

use crate::decide::{decide, total};
use crate::{
    BudgetSpec, Cost, Error, Hold, Holder, Ledger, NewPermit, PermitId, Reading, Record, Refusal,
    Request, ResolvedBudget, Session, System,
};

/// A monotonic clock and a way to sleep until admission may change.
pub trait Wait {
    /// Current time on the same clock as the deadline.
    fn now(&self) -> Instant;

    /// Return on a potential change or at the deadline. Spurious wakeups are allowed.
    fn wait_until(&mut self, deadline: Instant);
}

/// The answer to a request: a permit, or a refusal.
#[derive(Debug)]
pub enum Admission<P> {
    /// Admitted: the work may start.
    Admitted(P),
    /// Refused: why, and what to drop first.
    Refused(Refusal),
}

/// One host dispatch decision. Only the ready case owns a permit.
pub enum Dispatch<P> {
    /// Keep the permit for the operation's entire lifetime.
    Ready(P),
    /// A later attempt may fit. Nothing is reserved or queued here.
    Wait(Refusal),
    /// The request alone exceeds the budget.
    Refused(Refusal),
    /// The host withdrew the operation.
    Cancelled,
}

/// A permit held by this process. It stays in the ledger until it is released, dropped, or the
/// process ends.
pub struct Permit<H: Hold> {
    record: Record,
    hold: Option<H>,
}

impl<H: Hold> Permit<H> {
    /// The permit's id.
    pub fn id(&self) -> &PermitId {
        &self.record.id
    }

    /// The permit as the ledger holds it.
    pub fn record(&self) -> &Record {
        &self.record
    }

    /// Removes the permit from the ledger. Dropping the permit does the same, and ignores an error.
    pub fn release(mut self) -> Result<(), Error> {
        match self.hold.take() {
            Some(hold) => hold.release(),
            None => Ok(()),
        }
    }
}

impl<H: Hold> Drop for Permit<H> {
    fn drop(&mut self) {
        if let Some(hold) = self.hold.take() {
            // A drop cannot report an error. The permit is freed all the same when the process ends,
            // since the system lets go of its lock.
            let _ = hold.release();
        }
    }
}

impl<H: Hold> fmt::Debug for Permit<H> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Permit")
            .field("record", &self.record)
            .finish_non_exhaustive()
    }
}

/// The budget, the machine and every permit, as [`Budget::list`] finds them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    /// The budget in bytes, against this reading.
    pub budget: ResolvedBudget,
    /// The machine now.
    pub reading: Reading,
    /// What every permit together holds.
    pub used: Cost,
    /// Every live permit, oldest first.
    pub permits: Vec<PermitStatus>,
}

/// A live permit, with the memory the system charges its holder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermitStatus {
    /// The permit.
    pub record: Record,
    /// The memory the system charges to the holding process, in bytes, when it can be read.
    pub footprint: Option<u64>,
}

/// One machine-wide budget of memory and disk, over a ledger of permits and a reading of the
/// machine. Admission and list reclaim ended permits. Inspection and previews leave them intact.
pub struct Budget<L, S> {
    ledger: L,
    system: S,
    budget: BudgetSpec,
}

impl<L: Ledger, S: System> Budget<L, S> {
    /// A budget coordinator over `ledger` and `system`, with `budget`.
    pub fn new(ledger: L, system: S, budget: BudgetSpec) -> Budget<L, S> {
        Budget {
            ledger,
            system,
            budget,
        }
    }

    /// Asks to start the work of `request`. An admitted permit is held by this process: it is freed
    /// by [`Permit::release`], when it is dropped, or when the process ends.
    pub fn admit(&self, request: &Request) -> Result<Admission<Permit<L::Hold>>, Error> {
        let holder = Holder::Lock {
            pid: std::process::id(),
        };
        Ok(match self.decide(request, holder)? {
            Decided::Refused(refusal) => Admission::Refused(refusal),
            Decided::Fits(mut session, permit) => {
                let (record, hold) = session.hold(permit)?;
                Admission::Admitted(Permit {
                    record,
                    hold: Some(hold),
                })
            }
        })
    }

    /// Try the host-approved footprint once, regardless of earlier forecasts.
    /// Check cancellation before and after the ledger operation. The host owns
    /// later cancellation, bounded retries, and validation of the proposed cost.
    pub fn dispatch(
        &self,
        request: &Request,
        mut cancelled: impl FnMut() -> bool,
    ) -> Result<Dispatch<Permit<L::Hold>>, Error> {
        if cancelled() {
            return Ok(Dispatch::Cancelled);
        }
        let answer = self.admit(request)?;
        if cancelled() {
            if let Admission::Admitted(permit) = answer {
                permit.release()?;
            }
            return Ok(Dispatch::Cancelled);
        }
        Ok(match answer {
            Admission::Admitted(permit) => Dispatch::Ready(permit),
            Admission::Refused(r) if r.reason == crate::Reason::TooLarge => Dispatch::Refused(r),
            Admission::Refused(r) => Dispatch::Wait(r),
        })
    }

    /// Try once immediately. Retry temporary refusals on wakeups before the deadline.
    /// No transaction is held while sleeping. On expiry return the last refusal.
    pub fn admit_until(
        &self,
        request: &Request,
        deadline: Instant,
        wait: &mut impl Wait,
    ) -> Result<Admission<Permit<L::Hold>>, Error> {
        loop {
            let answer = self.admit(request)?;
            let Admission::Refused(ref refusal) = answer else {
                return Ok(answer);
            };
            if refusal.reason == crate::Reason::TooLarge || wait.now() >= deadline {
                return Ok(answer);
            }
            wait.wait_until(deadline);
            if wait.now() >= deadline {
                return Ok(answer);
            }
        }
    }

    /// Asks to start the work of `request` for the process `pid`. An admitted permit lives until it is
    /// released by id, or the process ends. A process that reuses the id later does not keep it.
    pub fn admit_for(&self, request: &Request, pid: u32) -> Result<Admission<Record>, Error> {
        let info = self
            .system
            .find_process(pid)?
            .ok_or(Error::NoSuchProcess(pid))?;
        let holder = Holder::Process {
            pid,
            started: info.started,
        };
        Ok(match self.decide(request, holder)? {
            Decided::Refused(refusal) => Admission::Refused(refusal),
            Decided::Fits(mut session, permit) => Admission::Admitted(session.record(permit)?),
        })
    }

    /// Removes a permit by its id, whoever holds it.
    pub fn release(&self, id: &PermitId) -> Result<(), Error> {
        let mut session = self.ledger.begin()?;
        if session.remove(id)? {
            Ok(())
        } else {
            Err(Error::NoSuchPermit(id.to_string()))
        }
    }

    /// Review every record without reclaiming permits.
    pub fn selection(&self) -> Result<crate::Selection, Error> {
        self.ledger.begin()?.inspect()
    }

    /// Clear only the reviewed selection, or return None if it changed.
    pub fn clear_reviewed(&self, reviewed: &crate::Selection) -> Result<Option<usize>, Error> {
        let mut session = self.ledger.begin()?;
        if &session.inspect()? != reviewed {
            return Ok(None);
        }
        session.clear().map(Some)
    }

    /// Inspect holders without reclaiming permits.
    pub fn inspect(&self) -> Result<crate::Inspection, Error> {
        Ok(crate::Inspection::read(&self.system, self.selection()?))
    }

    /// Test the current budget without creating a permit or reclaiming ended ones.
    pub fn preview(&self, request: &Request) -> Result<crate::Preview, Error> {
        crate::Preview::build(
            self.budget,
            self.system.measure_at(request.write_path.as_deref())?,
            self.inspect()?,
            request,
        )
    }

    /// The budget, the machine and every live permit.
    pub fn list(&self) -> Result<Status, Error> {
        self.list_at(None)
    }

    /// Show all permits with reserved disk totaled for the requested volume.
    pub fn list_at(&self, path: Option<&std::path::Path>) -> Result<Status, Error> {
        let reading = self.system.measure_at(path)?;
        let budget = self.budget.resolve(&reading)?;
        let mut session = self.ledger.begin()?;
        let live = self.sweep(&mut session)?;
        drop(session);
        let permits = live
            .iter()
            .map(|permit| PermitStatus {
                footprint: match permit.footprint {
                    crate::Footprint::Bytes(bytes) => Some(bytes),
                    _ => None,
                },
                record: permit.record.clone(),
            })
            .collect();
        Ok(Status {
            budget,
            reading,
            used: total(&live, reading.volume),
            permits,
        })
    }

    /// Removes every permit, whoever holds it, including one the ledger cannot read. How many there
    /// were.
    pub fn clear(&self) -> Result<usize, Error> {
        self.ledger.begin()?.clear()
    }

    /// Reads the machine, frees the permits of ended holders, and decides, keeping the transaction
    /// open when the request fits so that the permit is written in it.
    fn decide(&self, request: &Request, holder: Holder) -> Result<Decided<L::Session<'_>>, Error> {
        let cost = request.cost()?;
        let reading = self.system.measure_at(request.write_path.as_deref())?;
        let budget = self.budget.resolve(&reading)?;
        let mut session = self.ledger.begin()?;
        let live = self.sweep(&mut session)?;
        if let Err(refusal) = decide(request, cost, &budget, &reading, &live) {
            return Ok(Decided::Refused(refusal));
        }
        let permit = NewPermit {
            volume: reading.volume,
            consumer: request.consumer.clone(),
            class: request.class,
            cost,
            holder,
        };
        Ok(Decided::Fits(session, permit))
    }

    /// Removes the permits whose holders have ended, and returns the others. A lock that no process
    /// holds has ended; so has a process id with no process, or with a process that started at
    /// another time. When the system cannot say, the permit is kept.
    fn sweep(&self, session: &mut L::Session<'_>) -> Result<Vec<crate::Observed>, Error> {
        let mut live = Vec::new();
        let mut observe = crate::inspect::observer(&self.system);
        for entry in session.entries()? {
            let permit = observe(entry);
            if permit.life == crate::Life::Ended {
                session.remove(&permit.record.id)?;
            } else {
                live.push(permit);
            }
        }
        Ok(live)
    }
}

enum Decided<T> {
    Refused(Refusal),
    Fits(T, NewPermit),
}
