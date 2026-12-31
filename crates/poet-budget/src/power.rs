//! Offline comparison of two executions of the same workload. No permit is issued.

use std::collections::BTreeMap;
use std::time::Duration;

/// Host condition for a whole trace. Split a trace when the condition changes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Condition {
    /// External power and no thermal constraint.
    PluggedIn,
    /// Battery or thermal pressure.
    Constrained,
    /// No reliable observation of the host condition.
    Unknown,
}

/// One interval, starting at zero or at the previous interval's end.
#[derive(Clone, Copy, Debug)]
pub struct Window {
    /// Elapsed time at the end of the interval.
    pub end: Duration,
    /// Mean power in milliwatts. Preserve a gap as an explicit unknown interval.
    pub milliwatts: Option<u32>,
}

/// One work item, including unsuccessful attempts.
#[derive(Clone, Copy, Debug)]
pub struct Task<'a> {
    /// Stable workload key across the two executions.
    pub id: &'a str,
    /// Whether the caller verified the result.
    pub verified: bool,
    /// Submission to response for foreground requests, including queueing.
    /// Background tasks alone have no latency here.
    pub foreground: Option<Duration>,
}

/// A complete observation period, including idle and failed work.
#[derive(Clone, Copy, Debug)]
pub struct Trace<'a> {
    /// Sampled host condition.
    pub condition: Condition,
    /// End of the observation period.
    pub elapsed: Duration,
    /// Ordered intervals covering the entire period.
    pub windows: &'a [Window],
    /// The work attempted during this period.
    pub tasks: &'a [Task<'a>],
}

/// An energy interval. Milliwatts times nanoseconds give picojoules.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Summary {
    /// Duration including all idle intervals.
    pub elapsed: Duration,
    /// Slowest foreground response.
    pub foreground: Duration,
    /// Count of verified results.
    pub verified: usize,
    /// Energy assuming zero power during gaps.
    pub min_pj: u128,
    /// Energy assuming the declared power ceiling throughout gaps.
    pub max_pj: u128,
}

impl Summary {
    /// Verified tasks per joule, lower then upper bound, for display.
    /// An absent upper bound means no positive energy floor was observed.
    pub fn tasks_per_joule(self) -> (f64, Option<f64>) {
        if self.verified == 0 {
            return (0.0, Some(0.0));
        }
        let scaled = self.verified as f64 * 1e12;
        let upper = (self.min_pj > 0).then(|| scaled / self.min_pj as f64);
        (scaled / self.max_pj as f64, upper)
    }
}

/// A comparison of matched runs. Unknown host state never supports a change.
#[derive(Clone, Copy, Debug)]
pub struct Comparison {
    /// Original execution.
    pub baseline: Summary,
    /// Alternative execution.
    pub candidate: Summary,
    /// Strict efficiency gain even at adverse energy bounds, with no lost
    /// verification, longer elapsed time or slower foreground request.
    pub improves: bool,
}

fn summarize<'a>(trace: Trace<'a>, ceiling: u32) -> Option<(Summary, BTreeMap<&'a str, Task<'a>>)> {
    let mut previous = Duration::ZERO;
    let mut min_pj = 0u128;
    let mut max_pj = 0u128;
    for window in trace.windows {
        let ns = window.end.checked_sub(previous)?.as_nanos();
        if ns == 0 || window.milliwatts.is_some_and(|mw| mw > ceiling) {
            return None;
        }
        min_pj += ns * u128::from(window.milliwatts.unwrap_or(0));
        max_pj += ns * u128::from(window.milliwatts.unwrap_or(ceiling));
        previous = window.end;
    }
    if previous != trace.elapsed || max_pj == 0 {
        return None;
    }
    let mut tasks = BTreeMap::new();
    for task in trace.tasks {
        if task.id.is_empty() || tasks.insert(task.id, *task).is_some() {
            return None;
        }
    }
    let foreground = trace
        .tasks
        .iter()
        .filter_map(|task| task.foreground)
        .max()?;
    if foreground > trace.elapsed {
        return None;
    }
    let verified = trace.tasks.iter().filter(|task| task.verified).count();
    let summary = Summary {
        elapsed: trace.elapsed,
        foreground,
        verified,
        min_pj,
        max_pj,
    };
    Some((summary, tasks))
}

/// Compare complete traces under a common, independently justified power ceiling.
/// Returns `None` on invalid coverage, unmatched jobs, no foreground observation,
/// incompatible conditions, or arithmetic overflow. Keep unknown power windows
/// explicit, including at the beginning and end.
pub fn compare(before: Trace<'_>, after: Trace<'_>, ceiling_mw: u32) -> Option<Comparison> {
    if before.condition != after.condition {
        return None;
    }
    let (baseline, original) = summarize(before, ceiling_mw)?;
    let (candidate, revised) = summarize(after, ceiling_mw)?;
    if original.len() != revised.len() {
        return None;
    }
    let mut preserved = true;
    for (id, task) in original {
        let other = revised.get(id)?;
        preserved &= !task.verified || other.verified;
        match (task.foreground, other.foreground) {
            (Some(old), Some(new)) => preserved &= new <= old,
            (None, None) => {}
            _ => return None,
        }
    }
    let gain = baseline.min_pj.checked_mul(candidate.verified as u128)?
        > candidate.max_pj.checked_mul(baseline.verified as u128)?;
    Some(Comparison {
        baseline,
        candidate,
        improves: before.condition != Condition::Unknown
            && preserved
            && candidate.elapsed <= baseline.elapsed
            && gain,
    })
}
