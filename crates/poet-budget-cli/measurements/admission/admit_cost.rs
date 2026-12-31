//! What one decision costs on the real machine: a file ledger in a temporary folder that already
//! holds a few permits, the macOS system, and many admits and releases, each timed. Prints one JSON
//! object for ledgerbook: the median microseconds of an admit and of a release, their largest, and
//! whether every admit was admitted. Run by `admit-cost.toml`.

use std::time::Instant;

use poet_budget::{Admission, Amount, BudgetSpec, Class, Consumer, Cost, Damper, Field, Request};
use poet_budget_fs::FileLedger;
use poet_budget_macos::MacSystem;

/// The permits held for the whole run, so each decision reads a ledger that is not empty.
const HELD: usize = 8;
/// The decisions timed in one run.
const ROUNDS: usize = 200;

fn median(values: &mut [u128]) -> u128 {
    values.sort_unstable();
    values[values.len() / 2]
}

fn main() {
    let dir = std::env::temp_dir().join(format!("poet-budget-admit-cost-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let system = match MacSystem::new(std::env::temp_dir()) {
        Ok(system) => system,
        Err(error) => {
            eprintln!("admit_cost: {error}");
            std::process::exit(1);
        }
    };
    // A budget in bytes, so the run is the same whatever memory the machine has.
    let mut spec = BudgetSpec::default();
    spec.set(Field::Memory, Amount::Bytes(1 << 30));
    let damper = Damper::new(FileLedger::at(&dir), system, spec);
    let request = Request::new(
        Consumer::parse("measure").expect("a valid name"),
        Class::Real,
        Cost::new(1 << 20, 0),
    );

    let mut passed = true;
    let mut held = Vec::new();
    for _ in 0..HELD {
        match damper.admit(&request) {
            Ok(Admission::Admitted(permit)) => held.push(permit),
            _ => passed = false,
        }
    }
    let (mut admits, mut releases) = (Vec::new(), Vec::new());
    for _ in 0..ROUNDS {
        let start = Instant::now();
        let answer = damper.admit(&request);
        admits.push(start.elapsed().as_micros());
        match answer {
            Ok(Admission::Admitted(permit)) => {
                let start = Instant::now();
                passed &= permit.release().is_ok();
                releases.push(start.elapsed().as_micros());
            }
            _ => passed = false,
        }
    }
    drop(held);
    let _ = std::fs::remove_dir_all(&dir);
    if releases.is_empty() {
        releases.push(0);
    }
    println!(
        "{}",
        serde_json::json!({
            "admit_us": median(&mut admits),
            "admit_max_us": admits.iter().max(),
            "release_us": median(&mut releases),
            "release_max_us": releases.iter().max(),
            "rounds": ROUNDS,
            "held": HELD,
            "passed": passed,
        })
    );
}
