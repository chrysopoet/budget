//! Offline replay of peak costs. No live ledger, pressure readings or permits.

use std::collections::BTreeMap;
use std::time::Duration;

use crate::Cost;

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
