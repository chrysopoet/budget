//! Hand-computed synthetic controls. No hardware observation or live admission.
use poet_budget::power::{compare, Condition, Task, Trace, Window};
use std::time::Duration;

const fn seconds(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn sample(end: u64, milliwatts: Option<u32>) -> Window {
    Window {
        end: seconds(end),
        milliwatts,
    }
}

fn task(id: &str, verified: bool, latency: Option<u64>) -> Task<'_> {
    Task {
        id,
        verified,
        foreground: latency.map(seconds),
    }
}

fn trace<'a>(windows: &'a [Window], tasks: &'a [Task<'a>]) -> Trace<'a> {
    Trace {
        condition: Condition::PluggedIn,
        elapsed: seconds(4),
        windows,
        tasks,
    }
}

#[test]
fn compare_matched_work_under_external_power_and_constraints() {
    let tasks = [task("edit", true, Some(2)), task("build", true, None)];
    let earlier = [task("build", true, None), task("edit", true, Some(1))];
    let load = [sample(4, Some(2000))];
    let light = [sample(1, Some(2000)), sample(3, Some(1000))];
    let mut baseline = trace(&load, &tasks);
    let mut candidate = trace(&light, &earlier);
    candidate.elapsed = seconds(3);
    for condition in [Condition::PluggedIn, Condition::Constrained] {
        baseline.condition = condition;
        candidate.condition = condition;
        let result = compare(baseline, candidate, 3000).unwrap();
        assert_eq!(result.baseline.tasks_per_joule(), (0.25, Some(0.25)));
        assert_eq!(result.candidate.tasks_per_joule(), (0.5, Some(0.5)));
        assert_eq!(result.candidate.foreground, seconds(1));
        assert_eq!(result.candidate.elapsed, seconds(3));
        assert!(result.improves);
    }
    candidate.condition = Condition::Unknown;
    assert!(compare(baseline, candidate, 3000).is_none());
    baseline.condition = Condition::Unknown;
    assert!(!compare(baseline, candidate, 3000).unwrap().improves);
}

#[test]
fn bound_gaps_in_both_runs_and_refuse_ties() {
    let tasks = [task("edit", true, Some(1))];
    let load = [sample(4, Some(2000))];
    let missing = [sample(2, Some(1000)), sample(4, None)];
    let baseline = trace(&load, &tasks);
    let candidate = trace(&missing, &tasks);
    let tied = compare(baseline, candidate, 3000).unwrap();
    assert_eq!(tied.candidate.tasks_per_joule(), (0.125, Some(0.5)));
    assert!(!tied.improves);
    assert!(compare(baseline, candidate, 2500).unwrap().improves);
    let absent = [sample(4, None)];
    let unknown = trace(&absent, &tasks);
    let result = compare(unknown, candidate, 2500).unwrap();
    assert_eq!(result.baseline.tasks_per_joule(), (0.1, None));
    assert!(!result.improves);
    assert!(!compare(baseline, unknown, 2500).unwrap().improves);
}

#[test]
fn a_cheaper_run_cannot_trade_away_a_result_or_a_foreground_reply() {
    let tasks = [task("a", true, Some(1)), task("b", false, Some(3))];
    let load = [sample(4, Some(2000))];
    let light = [sample(4, Some(500))];
    let baseline = trace(&load, &tasks);
    for other in [
        [task("a", false, Some(1)), task("b", true, Some(3))],
        [task("a", true, Some(2)), task("b", true, Some(3))],
    ] {
        let result = compare(baseline, trace(&light, &other), 2000).unwrap();
        assert!(!result.improves);
    }
    let long = [sample(5, Some(500))];
    let mut slow = trace(&long, &tasks);
    slow.elapsed = seconds(5);
    assert!(!compare(baseline, slow, 2000).unwrap().improves);
}

#[test]
fn avoid_overflow_in_the_efficiency_comparison() {
    let tasks = [
        task("a", true, Some(1)),
        task("b", true, None),
        task("c", true, None),
        task("d", true, None),
        task("e", true, None),
    ];
    let load = [Window {
        end: Duration::MAX,
        milliwatts: Some(u32::MAX),
    }];
    let mut baseline = trace(&load, &tasks);
    baseline.elapsed = Duration::MAX;
    assert!(compare(baseline, baseline, u32::MAX).is_none());
}

#[test]
fn reject_incomplete_or_incomparable_work() {
    let tasks = [task("a", true, Some(1)), task("b", true, None)];
    let load = [sample(4, Some(2000))];
    let baseline = trace(&load, &tasks);
    for other in [
        [tasks[0], tasks[0]],
        [tasks[0], task("c", true, None)],
        [tasks[0], task("b", true, Some(1))],
        [task("a", true, Some(5)), tasks[1]],
        [task("a", true, None), tasks[1]],
    ] {
        assert!(compare(baseline, trace(&load, &other), 2000).is_none());
    }
    for windows in [
        [sample(1, None), sample(3, Some(1000))],
        [sample(4, Some(1000)), sample(4, None)],
        [sample(5, None), sample(4, Some(1000))],
        [sample(1, Some(2001)), sample(4, None)],
        [sample(1, Some(0)), sample(4, Some(0))],
    ] {
        assert!(compare(baseline, trace(&windows, &tasks), 2000).is_none());
    }
}
