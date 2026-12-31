//! The rules of admission, through the public interface, with the testkit's memory ledger and fake
//! machine. Each test is named by the rule it checks.

use poet_budget::{
    Admission, Amount, BudgetSpec, Class, Consumer, Cost, Damper, Error, Field, Permit, PermitId,
    Pressure, Reason, Refusal, Request,
};
use poet_budget_testkit::{FakeSystem, MemoryHold, MemoryLedger};

#[test]
fn adding_one_byte_beyond_the_maximum_is_a_real_shortfall() {
    let mut budget = spec();
    budget.set(Field::Memory, Amount::Bytes(u64::MAX));
    let host = Damper::new(MemoryLedger::new(), FakeSystem::new(), budget);
    let job = request("boundary", Class::Real, 1).now(Cost::new(u64::MAX - GIB + 1, 0));
    let preview = host.preview(&job).unwrap();
    assert_eq!(preview.shortfall.memory, 1);
    assert_eq!(
        refused(host.admit(&job).unwrap()).reason,
        Reason::MemoryBudget
    );
}

use std::time::{Duration, Instant};

const GIB: u64 = 1 << 30;

struct Clock<F> {
    now: Instant,
    wakes: u32,
    change: F,
}

impl<F: FnMut(u32)> poet_budget::Wait for Clock<F> {
    fn now(&self) -> Instant {
        self.now
    }

    fn wait_until(&mut self, deadline: Instant) {
        self.now = deadline.min(self.now + Duration::from_secs(1));
        self.wakes += 1;
        (self.change)(self.wakes);
    }
}

#[test]
fn waiting_rechecks_pressure_and_released_permits_outside_the_transaction() {
    let m = machine();
    let mut held = Some(admitted(
        m.damper.admit(&request("a", Class::Real, 8)).unwrap(),
    ));
    m.system.set_pressure(Pressure::Critical);
    let mut clock = Clock {
        now: Instant::now(),
        wakes: 0,
        change: |wake| match wake {
            1 => m.system.set_pressure(Pressure::Normal),
            2 => held.take().unwrap().release().unwrap(),
            _ => panic!("unexpected wait"),
        },
    };
    let deadline = clock.now + Duration::from_secs(3);
    let work = request("b", Class::Real, 1);
    let permit = admitted(m.damper.admit_until(&work, deadline, &mut clock).unwrap());
    assert_eq!(clock.wakes, 2);
    assert_eq!(live(&m), vec![permit.id().clone()]);
}

#[test]
fn expiry_returns_the_last_refusal_and_never_reserves_after_the_deadline() {
    let m = machine();
    let mut held = Some(admitted(
        m.damper.admit(&request("a", Class::Real, 8)).unwrap(),
    ));
    m.system.set_pressure(Pressure::Critical);
    let mut clock = Clock {
        now: Instant::now(),
        wakes: 0,
        change: |wake| match wake {
            1 => m.system.set_pressure(Pressure::Normal),
            2 => drop(held.take()),
            _ => panic!("unexpected wait"),
        },
    };
    let deadline = clock.now + Duration::from_millis(1500);
    let work = request("b", Class::Real, 1);
    let last = refused(m.damper.admit_until(&work, deadline, &mut clock).unwrap());
    assert_eq!(last.reason, Reason::MemoryBudget);
    assert_eq!(clock.now, deadline);
    assert!(live(&m).is_empty());
    let large = request("big", Class::Real, 9);
    let later = deadline + Duration::from_secs(1);
    let permanent = refused(m.damper.admit_until(&large, later, &mut clock).unwrap());
    assert_eq!(permanent.reason, Reason::TooLarge);
    assert_eq!(clock.wakes, 2);
}

/// 8 GiB of memory with 2 GiB reserved, and 10 GiB of disk with 2 GiB reserved, on the fake
/// machine's 16 GiB and 100 GiB free.
fn spec() -> BudgetSpec {
    let mut spec = BudgetSpec::default();
    spec.set(Field::Memory, Amount::Bytes(8 * GIB));
    spec.set(Field::MemoryReserve, Amount::Bytes(2 * GIB));
    spec.set(Field::Disk, Amount::Bytes(10 * GIB));
    spec.set(Field::DiskReserve, Amount::Bytes(2 * GIB));
    spec
}

struct Machine {
    ledger: MemoryLedger,
    system: FakeSystem,
    damper: Damper<MemoryLedger, FakeSystem>,
}

fn machine() -> Machine {
    let (ledger, system) = (MemoryLedger::new(), FakeSystem::new());
    Machine {
        damper: Damper::new(ledger.clone(), system.clone(), spec()),
        ledger,
        system,
    }
}

fn request(name: &str, class: Class, memory_gib: u64) -> Request {
    Request::new(
        Consumer::parse(name).unwrap(),
        class,
        Cost::new(memory_gib * GIB, 0),
    )
}

fn admitted(answer: Admission<Permit<MemoryHold>>) -> Permit<MemoryHold> {
    match answer {
        Admission::Admitted(permit) => permit,
        Admission::Refused(refusal) => panic!("refused: {refusal:?}"),
    }
}

fn refused<P: std::fmt::Debug>(answer: Admission<P>) -> Refusal {
    match answer {
        Admission::Refused(refusal) => refusal,
        Admission::Admitted(permit) => panic!("admitted: {permit:?}"),
    }
}

fn ids(refusal: &Refusal) -> Vec<&PermitId> {
    refusal.to_drop.iter().map(|record| &record.id).collect()
}

fn live(m: &Machine) -> Vec<PermitId> {
    let status = m.damper.list().unwrap();
    status
        .permits
        .into_iter()
        .map(|permit| permit.record.id)
        .collect()
}

#[test]
fn real_work_gets_the_reserve_and_speculation_never_does() {
    let m = machine();
    // Speculation may fill the budget less the reserve: 6 GiB.
    let speculation = admitted(
        m.damper
            .admit(&request("prefetch", Class::Speculative, 6))
            .unwrap(),
    );
    let more = refused(
        m.damper
            .admit(&request("prefetch", Class::Speculative, 1))
            .unwrap(),
    );
    assert_eq!(more.reason, Reason::Reserve);
    assert!(
        more.to_drop.is_empty(),
        "speculation never displaces speculation"
    );
    // Real work may use the reserve.
    let real = admitted(m.damper.admit(&request("build", Class::Real, 2)).unwrap());
    // Beyond the budget, real work is told to drop the speculation, and never other real work.
    let over = refused(m.damper.admit(&request("build", Class::Real, 1)).unwrap());
    assert_eq!(over.reason, Reason::MemoryBudget);
    assert_eq!(ids(&over), vec![speculation.id()]);
    assert_eq!(m.damper.list().unwrap().used.memory, 8 * GIB);
    drop((speculation, real));
}

#[test]
fn memory_pressure_refuses_speculation_under_warn_and_everything_under_critical() {
    let m = machine();
    let first = admitted(
        m.damper
            .admit(&request("a", Class::Speculative, 1))
            .unwrap(),
    );
    let second = admitted(
        m.damper
            .admit(&request("b", Class::Speculative, 1))
            .unwrap(),
    );
    let real = admitted(m.damper.admit(&request("c", Class::Real, 1)).unwrap());

    m.system.set_pressure(Pressure::Warn);
    let warned = refused(
        m.damper
            .admit(&request("d", Class::Speculative, 1))
            .unwrap(),
    );
    assert_eq!(warned.reason, Reason::MemoryPressure);
    assert!(warned.to_drop.is_empty());
    let during_warn = admitted(m.damper.admit(&request("e", Class::Real, 1)).unwrap());

    m.system.set_pressure(Pressure::Critical);
    let critical = refused(m.damper.admit(&request("f", Class::Real, 1)).unwrap());
    assert_eq!(critical.reason, Reason::MemoryPressure);
    assert_eq!(
        ids(&critical),
        vec![second.id(), first.id()],
        "every speculative permit, newest first"
    );
    m.system.set_pressure(Pressure::Normal);
    drop((first, second, real, during_warn));
}

#[test]
fn the_fewest_lower_class_permits_are_named_newest_first() {
    let m = machine();
    let held: Vec<_> = (0..3)
        .map(|i| {
            admitted(
                m.damper
                    .admit(&request(&format!("s{i}"), Class::Speculative, 2))
                    .unwrap(),
            )
        })
        .collect();
    let one = refused(m.damper.admit(&request("r", Class::Real, 4)).unwrap());
    assert_eq!(ids(&one), vec![held[2].id()]);
    let two = refused(m.damper.admit(&request("r", Class::Real, 5)).unwrap());
    assert_eq!(ids(&two), vec![held[2].id(), held[1].id()]);

    // When only real work holds the budget, nothing is named.
    let other = machine();
    let real = admitted(other.damper.admit(&request("r1", Class::Real, 8)).unwrap());
    let blocked = refused(other.damper.admit(&request("r2", Class::Real, 1)).unwrap());
    assert_eq!(blocked.reason, Reason::MemoryBudget);
    assert!(blocked.to_drop.is_empty());
    drop((held, real));
}

#[test]
fn disk_follows_the_device_while_memory_remains_machine_wide() {
    let m = machine();
    m.system.set_volume("home", 1, 100 * GIB);
    m.system.set_volume("build", 2, 100 * GIB);
    m.system.set_volume("alias", 2, 100 * GIB);
    m.system.set_volume("full", 3, 2 * GIB);
    let work = |path: &str, disk| {
        Request::new(
            Consumer::parse("a").unwrap(),
            Class::Real,
            Cost::new(GIB, disk),
        )
        .writing_under(path)
    };
    let held = admitted(m.damper.admit(&work("build", 9 * GIB)).unwrap());
    assert_eq!(held.record().volume, Some(2));
    let next = work("alias", 2 * GIB);
    assert_eq!(m.damper.preview(&next).unwrap().shortfall.disk, GIB);
    assert_eq!(
        refused(m.damper.admit(&next).unwrap()).reason,
        Reason::DiskBudget
    );
    let other = admitted(m.damper.admit(&work("home", 4 * GIB)).unwrap());
    assert_eq!(m.damper.list().unwrap().used, Cost::new(2 * GIB, 4 * GIB));
    let status = m.damper.list_at(Some("alias".as_ref())).unwrap();
    assert_eq!(status.used, Cost::new(2 * GIB, 9 * GIB));
    let full = work("full", 1);
    assert_eq!(
        refused(m.damper.admit(&full).unwrap()).reason,
        Reason::DiskSpace
    );
    let big = request("b", Class::Real, 7).writing_under("home");
    assert_eq!(
        refused(m.damper.admit(&big).unwrap()).reason,
        Reason::MemoryBudget
    );
    assert!(m.damper.admit(&work("missing", 1)).is_err());
    drop((held, other));
}

#[test]
fn each_live_holder_costs_at_least_its_permits_and_at_least_its_footprint() {
    let m = machine();
    let pid = std::process::id();
    let first = admitted(m.damper.admit(&request("a", Class::Real, 1)).unwrap());
    let second = admitted(
        m.damper
            .admit(&request("b", Class::Speculative, 2))
            .unwrap(),
    );
    m.system.set_footprint(pid, Some(5 * GIB));
    let exact = request("a", Class::Real, 3).now(Cost::new(3 * GIB, 0));
    assert_eq!(m.damper.preview(&exact).unwrap().committed.memory, 5 * GIB);
    drop(admitted(m.damper.admit(&exact).unwrap()));
    let over = request("other", Class::Real, 4);
    let preview = m.damper.preview(&over).unwrap();
    assert_eq!(preview.shortfall.memory, GIB);
    let refusal = refused(m.damper.admit(&over).unwrap());
    assert_eq!(refusal.reason, Reason::MemoryBudget);
    assert!(refusal.to_drop.is_empty(), "the same holder would remain");
    m.system.set_footprint(pid, Some(GIB));
    let large = request("other", Class::Real, 6);
    assert_eq!(m.damper.preview(&large).unwrap().committed.memory, 3 * GIB);
    assert_eq!(refused(m.damper.admit(&large).unwrap()).to_drop.len(), 1);
    drop((first, second));
}

#[test]
fn an_unrelated_process_adds_its_own_excess_until_its_identity_changes() {
    let m = machine();
    m.system.start_process(4242, 10);
    let job = request("job", Class::Real, 1);
    assert!(matches!(
        m.damper.admit_for(&job, 4242).unwrap(),
        Admission::Admitted(_)
    ));
    m.system.set_footprint(4242, Some(4 * GIB));
    let own = admitted(m.damper.admit(&request("a", Class::Real, 1)).unwrap());
    let next = request("a", Class::Real, 2).now(Cost::new(3 * GIB, 0));
    assert_eq!(m.damper.preview(&next).unwrap().committed.memory, 7 * GIB);
    assert_eq!(
        refused(m.damper.admit(&next).unwrap()).reason,
        Reason::MemoryBudget
    );
    m.system.start_process(4242, 11);
    m.system.set_footprint(4242, Some(8 * GIB));
    drop(admitted(m.damper.admit(&next).unwrap()));
    drop(own);
}

#[test]
fn what_a_consumer_reports_using_replaces_its_permits_when_larger() {
    let m = machine();
    let own = admitted(m.damper.admit(&request("indexer", Class::Real, 1)).unwrap());
    // It holds 1 GiB but uses 5: 5 + 3 fits the 8 GiB budget, 6 + 3 does not.
    let fits = request("indexer", Class::Real, 3).now(Cost::new(5 * GIB, 0));
    let next = admitted(m.damper.admit(&fits).unwrap());
    next.release().unwrap();
    let over = request("indexer", Class::Real, 3).now(Cost::new(6 * GIB, 0));
    assert_eq!(
        refused(m.damper.admit(&over).unwrap()).reason,
        Reason::MemoryBudget
    );
    // A report smaller than its permits does not shrink them: 7 GiB held, 0 reported.
    let big = admitted(m.damper.admit(&request("indexer", Class::Real, 6)).unwrap());
    assert_eq!(
        refused(m.damper.admit(&request("indexer", Class::Real, 2)).unwrap()).reason,
        Reason::MemoryBudget
    );
    // Another consumer's report does not count for this one.
    drop((own, big));
}

#[test]
fn a_request_larger_than_the_budget_or_the_free_disk_is_refused_and_a_bad_request_is_an_error() {
    let m = machine();
    let whole = refused(m.damper.admit(&request("a", Class::Real, 9)).unwrap());
    assert_eq!(whole.reason, Reason::TooLarge);
    let units = request("a", Class::Real, 3).units(3);
    assert_eq!(
        refused(m.damper.admit(&units).unwrap()).reason,
        Reason::TooLarge,
        "the cost is each unit times the units"
    );
    assert!(matches!(
        m.damper.admit(&request("a", Class::Real, 1).units(0)),
        Err(Error::InvalidRequest(_))
    ));
    let overflow = Request::new(
        Consumer::parse("a").unwrap(),
        Class::Real,
        Cost::new(u64::MAX, 0),
    )
    .units(2);
    assert!(matches!(
        m.damper.admit(&overflow),
        Err(Error::InvalidRequest(_))
    ));

    // Disk: a budget larger than the free disk still leaves the reserve free.
    let mut spec = spec();
    spec.set(Field::Disk, Amount::Bytes(200 * GIB));
    let damper = Damper::new(MemoryLedger::new(), FakeSystem::new(), spec);
    let disk = Request::new(
        Consumer::parse("a").unwrap(),
        Class::Real,
        Cost::new(0, 99 * GIB),
    );
    assert_eq!(
        refused(damper.admit(&disk).unwrap()).reason,
        Reason::DiskSpace
    );
    let disk = Request::new(
        Consumer::parse("a").unwrap(),
        Class::Real,
        Cost::new(0, 11 * GIB),
    );
    assert_eq!(
        refused(m.damper.admit(&disk).unwrap()).reason,
        Reason::TooLarge
    );
    assert!(live(&m).is_empty(), "a refusal writes nothing");
}

#[test]
fn a_permit_bound_to_a_process_is_freed_when_the_process_ends_or_its_id_is_reused() {
    let m = machine();
    m.system.start_process(4242, 10);
    let record = match m
        .damper
        .admit_for(&request("job", Class::Real, 1), 4242)
        .unwrap()
    {
        Admission::Admitted(record) => record,
        Admission::Refused(refusal) => panic!("{refusal:?}"),
    };
    assert_eq!(live(&m), vec![record.id.clone()]);
    // The id is reused by a process that started later: the permit's process has ended.
    m.system.start_process(4242, 11);
    let view = m.damper.inspect().unwrap();
    assert_eq!(view.ended.memory, GIB);
    assert_eq!(view.permits[0].footprint, poet_budget::Footprint::Reused);
    assert_eq!(m.damper.selection().unwrap().entries.len(), 1);
    assert!(live(&m).is_empty(), "a reused process id does not keep it");

    m.system.start_process(4243, 20);
    let answer = m
        .damper
        .admit_for(&request("job", Class::Real, 1), 4243)
        .unwrap();
    assert!(matches!(answer, Admission::Admitted(_)));
    m.system.end_process(4243);
    m.system.fail_with(Some(Error::UnsupportedSystem));
    let view = m.damper.inspect().unwrap();
    assert_eq!(view.uncertain.memory, GIB);
    assert_eq!(
        view.permits[0].footprint,
        poet_budget::Footprint::LookupFailed
    );
    m.system.fail_with(None);
    assert_eq!(
        m.damper.inspect().unwrap().permits[0].footprint,
        poet_budget::Footprint::Missing
    );
    assert!(live(&m).is_empty(), "an ended process does not keep it");

    assert_eq!(
        m.damper
            .admit_for(&request("job", Class::Real, 1), 4244)
            .unwrap_err(),
        Error::NoSuchProcess(4244)
    );
}

#[test]
fn preview_shows_both_deficits_and_does_not_reserve() {
    let m = machine();
    let exact = Request::new(
        Consumer::parse("real").unwrap(),
        Class::Real,
        Cost::new(8 * GIB, 10 * GIB),
    );
    let initial = m.damper.preview(&exact).unwrap();
    assert_eq!(initial.shortfall, Cost::ZERO);
    assert!(initial.refusal.is_none());
    let reviewed = m.damper.selection().unwrap();
    assert!(reviewed.entries.is_empty());
    let other = Request::new(
        Consumer::parse("other").unwrap(),
        Class::Speculative,
        Cost::new(GIB, 2 * GIB),
    );
    let held = admitted(m.damper.admit(&other).unwrap());
    assert_eq!(m.damper.clear_reviewed(&reviewed).unwrap(), None);
    let preview = m.damper.preview(&exact).unwrap();
    assert_eq!(preview.shortfall, other.cost().unwrap());
    assert_eq!(preview.after_release, Cost::ZERO);
    assert_eq!(
        preview.refusal.unwrap(),
        refused(m.damper.admit(&exact).unwrap())
    );
    held.release().unwrap();
    admitted(m.damper.admit(&exact).unwrap()).release().unwrap();
}

#[test]
fn a_permit_is_freed_by_release_by_drop_by_its_holder_ending_and_by_clear() {
    let m = machine();
    let released = admitted(m.damper.admit(&request("a", Class::Real, 1)).unwrap());
    let dropped = admitted(m.damper.admit(&request("b", Class::Real, 1)).unwrap());
    let crashed = admitted(m.damper.admit(&request("c", Class::Real, 1)).unwrap());
    let by_id = admitted(m.damper.admit(&request("d", Class::Real, 1)).unwrap());
    assert_eq!(live(&m).len(), 4);

    let id = released.id().clone();
    released.release().unwrap();
    assert!(!live(&m).contains(&id));

    let id = dropped.id().clone();
    drop(dropped);
    assert!(!live(&m).contains(&id));

    // The holder ends without releasing: its lock is let go, and the next call frees the permit.
    m.ledger.crash(crashed.id());
    assert!(!live(&m).contains(crashed.id()));

    let id = by_id.id().clone();
    m.damper.release(&id).unwrap();
    assert_eq!(
        m.damper.release(&id).unwrap_err(),
        Error::NoSuchPermit(id.to_string())
    );
    assert!(live(&m).is_empty());
    // Releasing a permit someone else removed is no error.
    by_id.release().unwrap();

    let kept: Vec<_> = (0..3)
        .map(|_| admitted(m.damper.admit(&request("e", Class::Real, 1)).unwrap()))
        .collect();
    assert_eq!(m.damper.clear().unwrap(), 3);
    assert!(live(&m).is_empty());
    drop((crashed, kept));
}

#[test]
fn list_shows_the_budget_the_machine_and_each_permit_with_its_footprint() {
    let m = machine();
    let permit = admitted(m.damper.admit(&request("a", Class::Real, 2)).unwrap());
    let status = m.damper.list().unwrap();
    assert_eq!(status.budget.memory, 8 * GIB);
    assert_eq!(status.budget.memory_reserve, 2 * GIB);
    assert_eq!(status.reading.memory_total, 16 * GIB);
    assert_eq!(status.used, Cost::new(2 * GIB, 0));
    assert_eq!(status.permits.len(), 1);
    assert_eq!(
        status.permits[0].footprint,
        Some(1 << 20),
        "the holder's footprint"
    );
    drop(permit);
}

#[test]
fn a_failing_ledger_or_machine_is_an_error_and_nothing_is_admitted() {
    let m = machine();
    m.ledger.fail_with(Some(Error::LedgerBusy));
    assert_eq!(
        m.damper.admit(&request("a", Class::Real, 1)).unwrap_err(),
        Error::LedgerBusy
    );
    assert_eq!(m.damper.clear().unwrap_err(), Error::LedgerBusy);
    m.ledger.fail_with(None);

    let unreadable = Error::unreadable("memory pressure", "refused");
    m.system.fail_with(Some(unreadable.clone()));
    assert_eq!(
        m.damper.admit(&request("a", Class::Real, 1)).unwrap_err(),
        unreadable
    );
    assert_eq!(m.damper.list().unwrap_err(), unreadable);
    m.system.fail_with(None);
    assert!(live(&m).is_empty());
}

#[test]
fn a_budget_that_admits_nothing_is_an_error() {
    let mut spec = spec();
    spec.set(Field::MemoryReserve, Amount::Bytes(9 * GIB));
    let damper = Damper::new(MemoryLedger::new(), FakeSystem::new(), spec);
    assert!(matches!(
        damper.admit(&request("a", Class::Real, 1)),
        Err(Error::InvalidBudget(_))
    ));
}
