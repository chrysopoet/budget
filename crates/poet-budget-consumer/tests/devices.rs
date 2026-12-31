//! Pinned Proportion capacity fixture, revision d497cb9.
use poet_budget::device::{
    plan, Device,
    Policy::{Equal, Single, Weighted},
};

fn pair() -> [Device; 2] {
    let mut rows = include_str!("devices.txt")
        .lines()
        .filter(|s| !s.starts_with('#'));
    [3_000_000, 500_000].map(|compute_ns| {
        let mut row = rows.next().unwrap().split_whitespace().rev();
        let transfer_ns = row.next().unwrap().parse().unwrap();
        let max_units = row.next().unwrap().parse().unwrap();
        Device {
            max_units,
            compute_ns: Some(compute_ns),
            transfer_ns: Some(transfer_ns),
        }
    })
}

#[test]
fn weight_by_compute_and_transfer_and_respect_each_bound() {
    let mut devices = pair();
    assert_eq!(plan(0..5, &devices, Equal).unwrap(), [0..3, 3..5]);
    assert_eq!(plan(0..5, &devices, Weighted).unwrap(), [0..1, 1..5]);
    assert_eq!(plan(0..5, &devices, Single).unwrap(), [0..0, 0..5]);
    assert_eq!(plan(0..12, &devices, Weighted).unwrap(), [0..3, 3..12]);
    assert!(plan(0..12, &devices, Equal).is_none());
    assert!(plan(0..13, &devices, Weighted).is_none());
    devices[1].transfer_ns = Some(20_000_000);
    assert_eq!(plan(0..3, &devices, Weighted).unwrap(), [0..3, 3..3]);
}

#[test]
fn loss_and_missing_rates_preserve_only_the_remaining_work() {
    let mut devices = pair();
    devices[1].compute_ns = None;
    assert_eq!(plan(2..7, &devices, Weighted).unwrap(), [2..2, 2..7]);
    assert!(plan(0..10, &devices, Weighted).is_none());
    devices[1].max_units = 0;
    assert_eq!(plan(2..5, &devices, Weighted).unwrap(), [2..5, 5..5]);
    assert!(plan(2..6, &devices, Weighted).is_none());
    devices[0].transfer_ns = None;
    assert_eq!(plan(2..5, &devices, Weighted), plan(2..5, &devices, Single));
}

#[test]
fn weighted_partition_matches_exhaustive_placement() {
    let mut devices = pair();
    for a in 1..=6 {
        for b in 1..=6 {
            for n in 0..=12 {
                devices[0].compute_ns = Some(a);
                devices[1].compute_ns = Some(b);
                devices[0].transfer_ns = Some(0);
                devices[1].transfer_ns = Some(0);
                let ranges = plan(0..n, &devices, Weighted).unwrap();
                let x = ranges[0].end;
                assert_eq!(ranges, [0..x, x..n]);
                assert!(x <= 3 && n - x <= 9);
                let elapsed = |k: u64| (a * k).max(b * (n - k));
                let best = (n.saturating_sub(9)..=3.min(n)).map(elapsed).min().unwrap();
                assert_eq!(elapsed(x), best);
            }
        }
    }
}
