//! `poet-budget` used as another product uses it: through the library crates alone, never the
//! command. A product composes the core with the adapters it wants, asks before each unit of work,
//! does the work while it holds the permit, and drops what the refusal names when memory runs
//! short.

use std::path::PathBuf;

use poet_budget::{
    Admission, Amount, BudgetSpec, Class, Consumer, Cost, Damper, Error, Field, Pressure, Reason,
    Request,
};
use poet_budget_fs::{FileLedger, Place};
use poet_budget_testkit::FakeSystem;

const MIB: u64 = 1 << 20;

#[test]
fn forecasts_do_not_admit_a_compiler_while_the_model_child_still_holds_memory() {
    use poet_budget::replay::{compare, Job, Outcome};
    use poet_budget::Dispatch;
    use std::time::Duration;

    let home = Home::new("observations");
    let mut spec = BudgetSpec::default();
    spec.set(Field::Memory, Amount::Bytes(4 * GIB));
    let host = Damper::new(Place::for_home(&home.0).ledger(), FakeSystem::new(), spec);
    let request = |name, bytes| {
        Request::new(
            Consumer::parse(name).unwrap(),
            Class::Real,
            Cost::new(bytes, 0),
        )
    };
    let model = request("model", 3 * GIB);
    let index = request("index", 2 * GIB);
    let compiler = request("compiler", 5 * GIB);
    let Dispatch::Ready(holder) = host.dispatch(&model, || false).unwrap() else {
        panic!("model should fit");
    };
    assert!(matches!(
        host.dispatch(&index, || false).unwrap(),
        Dispatch::Wait(_)
    ));
    assert!(matches!(
        host.dispatch(&index, || true).unwrap(),
        Dispatch::Cancelled
    ));
    let Dispatch::Refused(r) = host.dispatch(&compiler, || false).unwrap() else {
        panic!("compiler exceeds budget");
    };
    let seconds = Duration::from_secs;
    let prediction = |at, bytes| Job {
        arrival: seconds(at),
        duration: seconds(3),
        private: Cost::new(bytes, 0),
        shared: None,
    };
    let records = [
        (
            prediction(0, 3 * GIB),
            Outcome::Held {
                admitted: seconds(0),
                finished: seconds(3),
                released: seconds(7),
            },
        ),
        (prediction(1, 2 * GIB), Outcome::Withdrawn(seconds(2))),
        (prediction(3, MIB), Outcome::Denied(seconds(3), r.reason)),
        (prediction(4, MIB), Outcome::Waiting(seconds(6))),
    ];
    let limit = Cost::new(4 * GIB, 0);
    let before = host.list().unwrap().permits;
    let replay = compare(limit, &records).unwrap();
    assert_eq!(replay[0].cleanup, Some(seconds(4)));
    assert_eq!(replay[1].queued, seconds(1));
    assert!(replay[2].forecast.is_some());
    assert_eq!(
        replay[2].actual,
        Outcome::Denied(seconds(3), Reason::TooLarge)
    );
    assert_eq!(replay[3].queued, seconds(2));
    assert_eq!(host.list().unwrap().permits, before);
    holder.release().unwrap();
    assert!(host.list().unwrap().permits.is_empty());
    assert!(compare(limit, &[(prediction(4, 1), Outcome::Withdrawn(seconds(3)))]).is_none());
}
const GIB: u64 = 1 << 30;

#[test]
fn compounder_can_dispatch_only_while_holding_a_live_permit() {
    use poet_budget::Dispatch;

    let home = Home::new("dispatch");
    let mut budget = BudgetSpec::default();
    budget.set(Field::Memory, Amount::Bytes(4 * GIB));
    budget.set(Field::Disk, Amount::Bytes(4 * GIB));
    let host = Damper::new(Place::for_home(&home.0).ledger(), FakeSystem::new(), budget);
    let job = |memory, disk| {
        Request::new(
            Consumer::parse("index").unwrap(),
            Class::Real,
            Cost::new(memory, disk),
        )
    };
    let queued = job(2 * GIB, MIB);
    let Dispatch::Ready(active) = host.dispatch(&job(3 * GIB, 3 * GIB), || false).unwrap() else {
        panic!("initial operation should fit");
    };
    for (request, reason) in [
        (&queued, Reason::MemoryBudget),
        (&job(MIB, 2 * GIB), Reason::DiskBudget),
    ] {
        let Dispatch::Wait(wait) = host.dispatch(request, || false).unwrap() else {
            panic!("contention must defer the operation");
        };
        assert_eq!(wait.reason, reason);
        assert_eq!(host.list().unwrap().permits.len(), 1);
    }
    assert!(matches!(
        host.dispatch(&queued, || true).unwrap(),
        Dispatch::Cancelled
    ));
    active.release().unwrap();
    let mut checks = 0;
    let withdrawn = host
        .dispatch(&queued, || {
            checks += 1;
            checks == 2
        })
        .unwrap();
    assert!(matches!(withdrawn, Dispatch::Cancelled));
    assert!(host.list().unwrap().permits.is_empty());
    for _ in 0..2 {
        assert!(matches!(
            host.dispatch(&job(5 * GIB, 0), || false).unwrap(),
            Dispatch::Refused(_)
        ));
    }
    let Dispatch::Ready(permit) = host.dispatch(&queued, || false).unwrap() else {
        panic!("retry after release should fit");
    };
    permit.release().unwrap();
    assert!(host.list().unwrap().permits.is_empty());
}

/// A home of this test, removed when dropped.
struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Home {
        let dir = std::env::temp_dir().join(format!(
            "poet-budget-consumer-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Home(dir)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Two products share one budget through one ledger: an indexer doing real work, and a prefetcher
/// whose work is speculative. When memory runs short, the prefetcher's permits are named to drop,
/// and once it drops them, the indexer gets its permit.
#[test]
fn two_products_share_one_budget_and_speculation_gives_way() {
    let home = Home::new("share");
    let place = Place::for_home(&home.0);
    let mut spec = BudgetSpec::default();
    spec.set(Field::Memory, Amount::Bytes(4 * GIB));
    spec.set(Field::MemoryReserve, Amount::Bytes(GIB));
    let system = FakeSystem::new();
    let indexer = Damper::new(place.ledger(), system.clone(), spec);
    let prefetcher = Damper::new(
        FileLedger::at(place.root().join("ledger")),
        system.clone(),
        spec,
    );

    let guess = Request::new(
        Consumer::parse("prefetch").unwrap(),
        Class::Speculative,
        Cost::new(GIB, 0),
    );
    let mut guesses = Vec::new();
    while let Admission::Admitted(permit) = prefetcher.admit(&guess).unwrap() {
        guesses.push(permit);
    }
    assert_eq!(guesses.len(), 3, "speculation stops at the reserve");

    let job = Request::new(
        Consumer::parse("indexer").unwrap(),
        Class::Real,
        Cost::new(512 * MIB, 0),
    )
    .units(4);
    let Admission::Refused(refusal) = indexer.admit(&job).unwrap() else {
        panic!("2 GiB of real work does not fit beside 3 GiB of speculation in 4 GiB");
    };
    assert_eq!(refusal.reason, Reason::MemoryBudget);
    assert_eq!(refusal.to_drop.len(), 1, "one guess is enough to drop");
    assert_eq!(
        &refusal.to_drop[0].id,
        guesses.last().unwrap().id(),
        "the newest guess first"
    );

    // The prefetcher drops what was named, and the indexer asks again.
    guesses.pop().unwrap().release().unwrap();
    let Admission::Admitted(work) = indexer.admit(&job).unwrap() else {
        panic!("refused after the guess was dropped");
    };
    assert_eq!(work.record().cost.memory, 2 * GIB);

    // Under memory pressure, speculation waits while real work still gets the reserve.
    system.set_pressure(Pressure::Warn);
    let Admission::Refused(refusal) = prefetcher.admit(&guess).unwrap() else {
        panic!("speculation admitted under pressure");
    };
    assert_eq!(refusal.reason, Reason::MemoryPressure);
    drop(work);
    drop(guesses);
    assert!(
        indexer.list().unwrap().permits.is_empty(),
        "dropping a permit frees it"
    );
}

/// A product on macOS reads the real machine; on another system it is told so, with a constant error.
#[test]
fn a_product_reads_the_real_machine_where_it_is_supported() {
    let home = Home::new("machine");
    match poet_budget_macos::MacSystem::new(&home.0) {
        Ok(system) => {
            let damper = Damper::new(
                Place::for_home(&home.0).ledger(),
                system,
                BudgetSpec::default(),
            );
            let request = Request::new(
                Consumer::parse("tiny").unwrap(),
                Class::Real,
                Cost::new(MIB, 0),
            );
            let status = damper.list().unwrap();
            assert!(status.reading.memory_total > 0);
            assert!(status.budget.memory > 0);
            if status.reading.pressure != Pressure::Critical {
                let Admission::Admitted(permit) = damper.admit(&request).unwrap() else {
                    panic!("1 MiB of real work refused");
                };
                let listed = damper.list().unwrap();
                assert_eq!(listed.permits.len(), 1);
                assert!(
                    listed.permits[0].footprint.is_some(),
                    "this process's footprint is read"
                );
                permit.release().unwrap();
            }
        }
        Err(error) => {
            if cfg!(target_os = "macos") {
                panic!("the machine could not be read: {error}");
            }
            assert_eq!(error, Error::UnsupportedSystem);
        }
    }
}
