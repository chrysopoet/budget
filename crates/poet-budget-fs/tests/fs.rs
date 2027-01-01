//! The file ledger and the budget settings, on real files: the ledger contract, permits shared and
//! decided one at a time across threads, a permit freed when its holding process is killed, and the
//! order in which budget settings win.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Barrier};

use poet_budget::{
    Admission, Amount, BudgetSpec, Class, Consumer, Cost, Damper, Error, Field, Request,
};
use poet_budget_fs::{read_budget_with, FileLedger, Place};
use poet_budget_testkit::{ledger_contract, FakeSystem};

const GIB: u64 = 1 << 30;

#[test]
fn inspection_preserves_unreadable_records_and_interrupted_writes() {
    let dir = Scratch::new("inspect");
    let permits = dir.0.join("permits");
    std::fs::create_dir(&permits).unwrap();
    let damper = Damper::new(
        FileLedger::at(&dir.0),
        FakeSystem::new(),
        BudgetSpec::default(),
    );
    let path = permits.join("bad.json");
    let pending = permits.join("old.tmp");
    std::fs::write(&path, [255]).unwrap();
    std::fs::write(&pending, "pending").unwrap();
    let reviewed = damper.selection().unwrap();
    assert_eq!(damper.inspect().unwrap().unreadable, ["bad.json"]);
    assert_eq!(std::fs::read(&path).unwrap(), [255]);
    assert_eq!(std::fs::read(&pending).unwrap(), b"pending");
    std::fs::write(&path, "changed").unwrap();
    assert_eq!(damper.clear_reviewed(&reviewed).unwrap(), None);
    assert_eq!(std::fs::read(&path).unwrap(), b"changed");
    assert_eq!(
        damper.clear_reviewed(&damper.selection().unwrap()).unwrap(),
        Some(1)
    );
}

/// The variable that tells a re-run of this test binary to act as the holding process.
const CHILD: &str = "POET_BUDGET_FS_TEST_HOLD_IN";

/// A new, empty folder of this test run, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "poet-budget-fs-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn request(name: &str, memory: u64) -> Request {
    Request::new(
        Consumer::parse(name).unwrap(),
        Class::Real,
        Cost::new(memory, 0),
    )
}

fn fixed_budget(memory: u64) -> BudgetSpec {
    let mut spec = BudgetSpec::default();
    spec.set(Field::Memory, Amount::Bytes(memory));
    spec.set(Field::MemoryReserve, Amount::Bytes(0));
    spec
}

#[test]
fn the_file_ledger_passes_the_ledger_contract() {
    let scratch = Scratch::new("contract");
    let next = AtomicU32::new(0);
    ledger_contract(|| {
        FileLedger::at(
            scratch
                .path()
                .join(next.fetch_add(1, Ordering::Relaxed).to_string()),
        )
    });
}

#[test]
fn concurrent_requests_never_admit_more_than_the_budget() {
    const THREADS: usize = 16;
    let scratch = Scratch::new("concurrent");
    let start = Arc::new(Barrier::new(THREADS));
    let handles: Vec<_> = (0..THREADS)
        .map(|i| {
            let dir = scratch.path().to_path_buf();
            let start = Arc::clone(&start);
            std::thread::spawn(move || {
                // Each thread opens the ledger itself, as each process does.
                let damper = Damper::new(
                    FileLedger::at(dir),
                    FakeSystem::new(),
                    fixed_budget(4 * GIB),
                );
                start.wait();
                match damper.admit(&request(&format!("t{i}"), GIB)).unwrap() {
                    Admission::Admitted(permit) => Some(permit),
                    Admission::Refused(_) => None,
                }
            })
        })
        .collect();
    let permits: Vec<_> = handles
        .into_iter()
        .filter_map(|handle| handle.join().unwrap())
        .collect();
    assert_eq!(permits.len(), 4, "exactly 4 of 1 GiB fit a budget of 4 GiB");
    let damper = Damper::new(
        FileLedger::at(scratch.path()),
        FakeSystem::new(),
        fixed_budget(4 * GIB),
    );
    assert_eq!(damper.list().unwrap().used.memory, 4 * GIB);
    drop(permits);
    assert!(
        damper.list().unwrap().permits.is_empty(),
        "dropped permits are freed"
    );
}

/// Run by the next test in a process of its own: takes a permit, says so, and waits to be killed.
#[test]
fn child_holds_a_permit_until_killed() {
    let Some(dir) = std::env::var_os(CHILD) else {
        return;
    };
    let dir = PathBuf::from(dir);
    let damper = Damper::new(
        FileLedger::at(&dir),
        FakeSystem::new(),
        fixed_budget(4 * GIB),
    );
    let Admission::Admitted(permit) = damper.admit(&request("child", GIB)).unwrap() else {
        panic!("the child was refused");
    };
    // The test harness can prefix stdout with the test name. Publish a
    // complete ID in the private fixture and exit on EOF if the parent dies.
    let pending = dir.join("pending");
    std::fs::write(&pending, permit.id().to_string()).unwrap();
    std::fs::rename(pending, dir.join("ready")).unwrap();
    std::io::stdin().read_line(&mut String::new()).unwrap();
}

#[test]
fn a_permit_is_freed_when_its_process_is_killed() {
    let scratch = Scratch::new("killed");
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "child_holds_a_permit_until_killed"])
        .env(CHILD, scratch.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let ready = scratch.path().join("ready");
    let start = std::time::Instant::now();
    while !ready.try_exists().unwrap() {
        if let Some(status) = child.try_wait().unwrap() {
            panic!("permit child exited before readiness: {status}");
        }
        if start.elapsed() >= std::time::Duration::from_secs(10) {
            let _ = child.kill();
            child.wait().unwrap();
            panic!("permit child did not publish its ID");
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let id = std::fs::read_to_string(ready).unwrap();
    let damper = Damper::new(
        FileLedger::at(scratch.path()),
        FakeSystem::new(),
        fixed_budget(4 * GIB),
    );
    let live: Vec<String> = damper
        .list()
        .unwrap()
        .permits
        .iter()
        .map(|p| p.record.id.to_string())
        .collect();
    assert_eq!(live, vec![id], "the child's permit is live while it runs");

    child.kill().unwrap();
    child.wait().unwrap();
    assert!(
        damper.list().unwrap().permits.is_empty(),
        "the killed process's permit is freed"
    );
    assert!(
        std::fs::read_dir(scratch.path().join("permits"))
            .unwrap()
            .next()
            .is_none(),
        "no file of it is left"
    );
}

#[test]
fn a_record_that_cannot_be_read_is_an_error_and_clear_removes_it() {
    let scratch = Scratch::new("corrupt");
    let damper = Damper::new(
        FileLedger::at(scratch.path()),
        FakeSystem::new(),
        fixed_budget(4 * GIB),
    );
    assert!(damper.list().unwrap().permits.is_empty());
    std::fs::write(scratch.path().join("permits").join("bad.json"), "{").unwrap();
    assert!(matches!(damper.list(), Err(Error::LedgerCorrupt { .. })));
    assert_eq!(damper.clear().unwrap(), 1);
    assert!(damper.list().unwrap().permits.is_empty());
}

#[test]
fn a_flag_wins_over_the_environment_which_wins_over_the_config_file_which_wins_over_the_default() {
    let scratch = Scratch::new("budget");
    let place = Place::for_home(scratch.path());
    let env_memory = |name: &str| (name == "POET_BUDGET_MEMORY").then(|| "40%".to_string());
    let no_env = |_: &str| None;
    let flag = [(Field::Memory, "12GiB", "--memory")];

    assert_eq!(
        read_budget_with(&place, &[], no_env).unwrap(),
        BudgetSpec::default(),
        "no file, no variable, no flag: the default"
    );
    std::fs::create_dir_all(place.root()).unwrap();
    std::fs::write(
        place.config(),
        "memory = \"30%\"\ndisk_reserve = 1073741824\n",
    )
    .unwrap();
    let from_file = read_budget_with(&place, &[], no_env).unwrap();
    assert_eq!(from_file.get(Field::Memory), Amount::Percent(30));
    assert_eq!(from_file.get(Field::DiskReserve), Amount::Bytes(GIB));
    assert_eq!(
        from_file.get(Field::Disk),
        Amount::Percent(10),
        "the rest keep their default"
    );
    assert_eq!(
        read_budget_with(&place, &[], env_memory)
            .unwrap()
            .get(Field::Memory),
        Amount::Percent(40)
    );
    assert_eq!(
        read_budget_with(&place, &flag, env_memory)
            .unwrap()
            .get(Field::Memory),
        Amount::Bytes(12 * GIB)
    );

    // A wrong value names where it came from; an unknown key is refused.
    let wrong = read_budget_with(&place, &[(Field::Disk, "lots", "--disk")], no_env).unwrap_err();
    assert!(
        matches!(&wrong, Error::InvalidBudget(detail) if detail.contains("--disk")),
        "{wrong}"
    );
    let env_wrong = |name: &str| (name == "POET_BUDGET_DISK").then(|| "200%".to_string());
    let wrong = read_budget_with(&place, &[], env_wrong).unwrap_err();
    assert!(
        matches!(&wrong, Error::InvalidBudget(detail) if detail.contains("POET_BUDGET_DISK")),
        "{wrong}"
    );
    std::fs::write(place.config(), "memroy = \"30%\"\n").unwrap();
    assert!(matches!(
        read_budget_with(&place, &[], no_env),
        Err(Error::InvalidBudget(_))
    ));
}

#[test]
fn cached_sequence_stays_monotonic_across_entries_removes_writes_and_clear() {
    use poet_budget::{Hold, Holder, Ledger, NewPermit, Session};

    let scratch = Scratch::new("seq-cache");
    let ledger = FileLedger::at(scratch.path());
    let pid = std::process::id();
    let new_lock = |name: &str| NewPermit {
        volume: Some(1),
        consumer: Consumer::parse(name).unwrap(),
        class: Class::Real,
        cost: Cost::new(GIB, 0),
        holder: Holder::Lock { pid },
    };
    let new_proc = |name: &str| NewPermit {
        volume: Some(1),
        consumer: Consumer::parse(name).unwrap(),
        class: Class::Real,
        cost: Cost::new(GIB, 0),
        holder: Holder::Process { pid, started: 42 },
    };

    // Seed two permits in a first session.
    let mut session = ledger.begin().unwrap();
    let (p1, h1) = session.hold(new_lock("a")).unwrap();
    let (p2, h2) = session.hold(new_lock("b")).unwrap();
    assert_eq!((p1.seq, p2.seq), (1, 2));
    drop(session);

    // In a new session: entries() populates max_seq, remove() does not regress it, and
    // subsequent hold()/record() advance monotonically without re-scanning.
    let mut session = ledger.begin().unwrap();
    assert_eq!(session.entries().unwrap().len(), 2);
    assert!(session.remove(&p2.id).unwrap());
    let (p3, h3) = session.hold(new_lock("c")).unwrap();
    let p4 = session.record(new_proc("d")).unwrap();
    assert!(p3.seq > p2.seq, "seq must not regress after remove");
    assert_eq!(p4.seq, p3.seq + 1);

    // clear() resets cached max_seq to 0 so the next permit starts at 1.
    assert_eq!(session.clear().unwrap(), 3);
    let (p5, h5) = session.hold(new_lock("e")).unwrap();
    assert_eq!(p5.seq, 1);
    drop(session);

    // A fresh session calling hold() directly (without entries()) lazily scans existing permits.
    let mut session = ledger.begin().unwrap();
    let (p6, h6) = session.hold(new_lock("f")).unwrap();
    assert_eq!(p6.seq, 2);
    drop(session);

    // Releasing holds leaves no `.json` or `.lock` files behind.
    h1.release().unwrap();
    h2.release().unwrap();
    h3.release().unwrap();
    h5.release().unwrap();
    h6.release().unwrap();
    assert!(
        std::fs::read_dir(scratch.path().join("permits"))
            .unwrap()
            .next()
            .is_none(),
        "released holds must remove both .json and .lock files"
    );

    // A corrupt record is still rejected when hold() triggers the lazy scan.
    std::fs::write(scratch.path().join("permits").join("bad.json"), "{").unwrap();
    let mut session = ledger.begin().unwrap();
    assert!(matches!(
        session.hold(new_lock("g")),
        Err(Error::LedgerCorrupt { .. })
    ));
}
