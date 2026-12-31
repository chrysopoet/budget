//! Synthetic traces for the offline host adapter.

use std::time::Duration;

use poet_budget::replay::{schedule, Job};
use poet_budget::Cost;

#[test]
fn reserve_expiry_bounds_compiler_wait_but_can_miss_the_repair_deadline() {
    use poet_budget::replay::{Cycle, Forecast};
    let s = Duration::from_secs;
    let mut cycle = Cycle {
        capacity: 10,
        model: 6,
        compiler: 5,
        headroom: [Some(5), Some(6)],
        generation: s(2),
        idle: s(1),
        build: s(2),
        reload: s(3),
        repair: s(1),
        deadline: s(9),
    };
    let complete = |wait, reload, elapsed, late| Forecast::Complete {
        wait: s(wait),
        reload: s(reload),
        elapsed: s(elapsed),
        late,
    };
    assert_eq!(cycle.forecast(Some(s(0))), complete(0, 3, 9, false));
    assert_eq!(cycle.forecast(Some(s(4))), complete(3, 3, 12, true));
    assert_eq!(cycle.forecast(None), Forecast::Starved);
    cycle.capacity = 11;
    assert_eq!(cycle.forecast(Some(s(4))), complete(0, 0, 6, false));
    assert_eq!(cycle.forecast(None), complete(0, 0, 6, false));
    cycle.headroom[1] = Some(5);
    assert_eq!(cycle.forecast(Some(s(3))), Forecast::Refused);
    cycle.headroom[0] = None;
    assert_eq!(cycle.forecast(None), Forecast::Refused);
}

fn job(arrival: u64, duration: u64, memory: u64, shared: Option<(u64, u64)>) -> Job {
    Job {
        arrival: Duration::from_secs(arrival),
        duration: Duration::from_secs(duration),
        private: Cost::new(memory, 1),
        shared,
    }
}

#[test]
fn the_branch_waits_for_the_slow_build_without_double_charging_the_idle_model() {
    let limit = Cost::new(10, 3);
    for build_time in [3, 8] {
        let pages = Some((1, 4));
        let jobs = [
            job(0, 20, 1, pages),
            job(0, build_time, 4, None),
            job(1, 10, 1, pages),
            job(2, 1, 3, pages),
        ];
        let trace = schedule(limit, &jobs).unwrap();
        assert_eq!(trace[2].unwrap().used, limit);
        assert_eq!(trace[3].unwrap().start, Duration::from_secs(build_time));
        assert_eq!(trace[3].unwrap().used, Cost::new(9, 3));
        assert!(trace.iter().all(|i| i.unwrap().used.fits(limit)));
        let mut independent = jobs;
        independent[2].shared = Some((2, 4));
        let fresh = schedule(limit, &independent).unwrap();
        assert_eq!(fresh[2].unwrap().start, Duration::from_secs(build_time));
        independent[2].shared = Some((1, 5));
        assert!(schedule(limit, &independent).is_none());
    }
}

#[test]
fn overflow_and_oversized_jobs_cannot_block_a_later_request() {
    let jobs = [
        job(0, 1, u64::MAX, Some((1, 1))),
        job(0, 2, 11, None),
        job(0, 1, 10, None),
    ];
    let result = schedule(Cost::new(10, 1), &jobs).unwrap();
    assert_eq!(&result[..2], &[None, None]);
    assert_eq!(result[2].unwrap().start, Duration::ZERO);
}
