//! Offline replay of peak costs. No live ledger, pressure readings or permits.

use std::collections::BTreeMap;
use std::time::Duration;

use crate::Cost;

/// One synthetic generate, idle, compile and repair cycle. All times are
/// durations from the preceding phase, except the deadline from cycle start.
pub struct Cycle {
    /// Common memory budget in bytes.
    pub capacity: u64,
    /// Whole model in bytes, held from generation through the warm reserve.
    pub model: u64,
    /// Compiler peak in bytes.
    pub compiler: u64,
    /// Observed additional bytes available before compilation and repair,
    /// respectively, after any planned releases.
    pub headroom: [Option<u64>; 2],
    /// Initial generation time, starting with the model already loaded.
    pub generation: Duration,
    /// Delay before the compiler request.
    pub idle: Duration,
    /// Compiler running time.
    pub build: Duration,
    /// Cost of restoring a released model.
    pub reload: Duration,
    /// Final repair time.
    pub repair: Duration,
    /// End-to-end deadline.
    pub deadline: Duration,
}

/// Offline forecast only. Timings assume instantaneous release.
#[derive(Debug, PartialEq, Eq)]
pub enum Forecast {
    /// The compiler can never start while the model stays resident.
    Starved,
    /// Insufficient capacity, missing headroom or arithmetic overflow.
    Refused,
    /// Simulated completion, including late work.
    Complete {
        /// Compiler wait after the idle phase.
        wait: Duration,
        /// Time spent reloading.
        reload: Duration,
        /// End of repair since cycle start.
        elapsed: Duration,
        /// Whether repair finished after the deadline.
        late: bool,
    },
}

impl Cycle {
    /// None retains indefinitely. Zero unloads immediately after generation.
    /// A finite reserve expires even during a build. No live permit is issued.
    pub fn forecast(&self, reserve: Option<Duration>) -> Forecast {
        self.simulate(reserve).unwrap_or(Forecast::Refused)
    }

    fn simulate(&self, reserve: Option<Duration>) -> Option<Forecast> {
        if self.model > self.capacity || self.compiler > self.capacity {
            return None;
        }
        let start = if self.compiler > self.capacity - self.model {
            let Some(expiry) = reserve else {
                return Some(Forecast::Starved);
            };
            expiry.max(self.idle)
        } else {
            self.idle
        };
        if self.headroom[0]? < self.compiler {
            return None;
        }
        let end = start.checked_add(self.build)?;
        let reload = if reserve.is_some_and(|expiry| expiry <= end) {
            if self.headroom[1]? < self.model {
                return None;
            }
            self.reload
        } else {
            Duration::ZERO
        };
        let elapsed = self
            .generation
            .checked_add(end)?
            .checked_add(reload)?
            .checked_add(self.repair)?;
        Some(Forecast::Complete {
            wait: start - self.idle,
            reload,
            elapsed,
            late: elapsed > self.deadline,
        })
    }
}

/// Host observations relative to the same origin as the forecast.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Still deferred when the trace ended.
    Waiting(Duration),
    /// Refusal time and reason.
    Denied(Duration, crate::Reason),
    /// Withdrawn while queued.
    Withdrawn(Duration),
    /// The live permit interval, including time waiting for the last child.
    Held {
        /// Actual admission.
        admitted: Duration,
        /// Main task finished or was cancelled.
        finished: Duration,
        /// Actual permit release.
        released: Duration,
    },
}

/// A paired observation. Neither side can authorize work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Comparison {
    /// Predicted interval, absent for an oversized proposal.
    pub forecast: Option<Interval>,
    /// Recorded decision and timestamps.
    pub actual: Outcome,
    /// Duration before admission, denial, withdrawal or the observation cutoff.
    pub queued: Duration,
    /// Additional hold after completion, absent without admission.
    pub cleanup: Option<Duration>,
}

/// Compare each arrival to its host observation, in input order. Reject
/// contradictory timestamps. Forecasts do not use the subsequent outcomes.
pub fn compare(limit: Cost, records: &[(Job, Outcome)]) -> Option<Vec<Comparison>> {
    let jobs: Vec<_> = records.iter().map(|(job, _)| *job).collect();
    let forecasts = schedule(limit, &jobs)?;
    let mut result = Vec::new();
    for (&(job, actual), forecast) in records.iter().zip(forecasts) {
        let (decision, cleanup) = match actual {
            Outcome::Waiting(at) | Outcome::Denied(at, _) | Outcome::Withdrawn(at) => (at, None),
            Outcome::Held {
                admitted,
                finished,
                released,
            } => {
                finished.checked_sub(admitted)?;
                (admitted, Some(released.checked_sub(finished)?))
            }
        };
        result.push(Comparison {
            forecast,
            actual,
            queued: decision.checked_sub(job.arrival)?,
            cleanup,
        });
    }
    Some(result)
}

/// One arrival in a trace. Use separate jobs for distinct peak intervals.
#[derive(Clone, Copy)]
pub struct Job {
    /// Time since the start of the trace.
    pub arrival: Duration,
    /// Time until the last holder exits, including idle periods.
    pub duration: Duration,
    /// Memory and disk bytes exclusive to this job.
    pub private: Cost,
    /// Identity and memory bytes of one verified, identical set of pages.
    pub shared: Option<(u64, u64)>,
}

/// Simulated interval. This type carries no permission to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Interval {
    /// First time the job fits after earlier jobs in the queue.
    pub start: Duration,
    /// Exclusive end.
    pub end: Duration,
    /// Total usage immediately after this admission.
    pub used: Cost,
}

/// Replay in arrival order, returning None for each individually oversized job.
/// Invalid order, zero duration, contradictory sharing or time overflow reject
/// the trace. A blocked head waits for the earliest release before trying again.
pub fn schedule(limit: Cost, jobs: &[Job]) -> Option<Vec<Option<Interval>>> {
    let mut sizes = BTreeMap::new();
    let mut active = Vec::<(Duration, Job)>::new();
    let mut results = Vec::new();
    let mut now = Duration::ZERO;
    let mut previous = Duration::ZERO;
    for &job in jobs {
        if job.arrival < previous || job.duration.is_zero() {
            return None;
        }
        previous = job.arrival;
        if let Some((id, bytes)) = job.shared {
            if sizes.insert(id, bytes).is_some_and(|old| old != bytes) {
                return None;
            }
        }
        now = now.max(job.arrival);
        if !usage(&[], job).is_some_and(|cost| cost.fits(limit)) {
            results.push(None);
            continue;
        }
        loop {
            active.retain(|(end, _)| *end > now);
            if let Some(used) = usage(&active, job).filter(|cost| cost.fits(limit)) {
                let end = now.checked_add(job.duration)?;
                active.push((end, job));
                results.push(Some(Interval {
                    start: now,
                    end,
                    used,
                }));
                break;
            }
            now = active.iter().map(|(end, _)| *end).min()?;
        }
    }
    Some(results)
}

fn usage(active: &[(Duration, Job)], next: Job) -> Option<Cost> {
    let mut seen = std::collections::BTreeSet::new();
    let mut cost = Cost::ZERO;
    for job in active.iter().map(|(_, job)| job).chain([&next]) {
        cost = cost.checked_add(job.private)?;
        if let Some((id, bytes)) = job.shared {
            if seen.insert(id) {
                cost.memory = cost.memory.checked_add(bytes)?;
            }
        }
    }
    Some(cost)
}
