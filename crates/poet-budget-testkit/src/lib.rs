//! Test support for `poet-budget`: [`MemoryLedger`] and [`FakeSystem`], which fail on demand, and
//! the contracts every [`Ledger`] and every [`System`] passes ([`ledger_contract`],
//! [`system_contract`]).
#![warn(missing_docs)]

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard};

use poet_budget::{
    Class, Consumer, Cost, Entry, Error, Hold, Holder, Ledger, NewPermit, PermitId, Pressure,
    ProcessInfo, Reading, Record, Session, System,
};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Default)]
struct LedgerState {
    permits: BTreeMap<u64, (Record, bool)>,
    next: u64,
    fail: Option<Error>,
}

/// A ledger in memory, shared by its clones as a file ledger is shared by processes. A clone stands
/// for another process.
#[derive(Clone, Default)]
pub struct MemoryLedger {
    state: Arc<Mutex<LedgerState>>,
    // Taken for the length of a session, as a file ledger takes its lock.
    session: Arc<Mutex<()>>,
}

impl MemoryLedger {
    /// An empty ledger.
    pub fn new() -> MemoryLedger {
        MemoryLedger::default()
    }

    /// Makes every later [`Ledger::begin`] fail with `error`, or succeed again with `None`.
    pub fn fail_with(&self, error: Option<Error>) {
        lock(&self.state).fail = error;
    }

    /// Ends the holder of a lock-held permit, as when its process is killed: the lock is let go, and
    /// the permit stays in the ledger until a sweep finds it.
    pub fn crash(&self, id: &PermitId) {
        for (record, held) in lock(&self.state).permits.values_mut() {
            if &record.id == id {
                *held = false;
            }
        }
    }
}

/// A transaction on a [`MemoryLedger`].
pub struct MemorySession<'a> {
    ledger: &'a MemoryLedger,
    _turn: MutexGuard<'a, ()>,
}

impl MemorySession<'_> {
    fn insert(&mut self, permit: NewPermit, held: bool) -> Record {
        let mut state = lock(&self.ledger.state);
        state.next += 1;
        let seq = state.next;
        let record = Record {
            volume: permit.volume,
            id: PermitId::parse(&format!("m{seq}")).expect("a valid id"),
            consumer: permit.consumer,
            class: permit.class,
            cost: permit.cost,
            holder: permit.holder,
            seq,
        };
        state.permits.insert(seq, (record.clone(), held));
        record
    }
}

impl Ledger for MemoryLedger {
    type Hold = MemoryHold;
    type Session<'a> = MemorySession<'a>;

    fn begin(&self) -> Result<MemorySession<'_>, Error> {
        if let Some(error) = lock(&self.state).fail.clone() {
            return Err(error);
        }
        Ok(MemorySession {
            ledger: self,
            _turn: lock(&self.session),
        })
    }
}

impl Session for MemorySession<'_> {
    type Hold = MemoryHold;

    fn entries(&mut self) -> Result<Vec<Entry>, Error> {
        Ok(lock(&self.ledger.state)
            .permits
            .values()
            .map(|(record, held)| Entry {
                record: record.clone(),
                lock_held: matches!(record.holder, Holder::Lock { .. }) && *held,
            })
            .collect())
    }

    fn hold(&mut self, permit: NewPermit) -> Result<(Record, MemoryHold), Error> {
        let record = self.insert(permit, true);
        let hold = MemoryHold {
            ledger: self.ledger.clone(),
            id: record.id.clone(),
        };
        Ok((record, hold))
    }

    fn record(&mut self, permit: NewPermit) -> Result<Record, Error> {
        Ok(self.insert(permit, false))
    }

    fn remove(&mut self, id: &PermitId) -> Result<bool, Error> {
        let mut state = lock(&self.ledger.state);
        let before = state.permits.len();
        state.permits.retain(|_, (record, _)| &record.id != id);
        Ok(state.permits.len() != before)
    }

    fn clear(&mut self) -> Result<usize, Error> {
        let mut state = lock(&self.ledger.state);
        let count = state.permits.len();
        state.permits.clear();
        Ok(count)
    }
}

/// The lock of a permit in a [`MemoryLedger`].
pub struct MemoryHold {
    ledger: MemoryLedger,
    id: PermitId,
}

impl Hold for MemoryHold {
    fn release(self) -> Result<(), Error> {
        let mut session = self.ledger.begin()?;
        session.remove(&self.id)?;
        Ok(())
    }
}

struct SystemState {
    volumes: HashMap<std::path::PathBuf, (u64, u64)>,
    reading: Reading,
    processes: HashMap<u32, ProcessInfo>,
    fail: Option<Error>,
}

/// A machine whose readings and processes the test sets. It starts with 16 GiB of memory, normal
/// pressure, 100 GiB of free disk, and the current process running. Its clones share one machine.
#[derive(Clone)]
pub struct FakeSystem {
    state: Arc<Mutex<SystemState>>,
}

impl Default for FakeSystem {
    fn default() -> FakeSystem {
        FakeSystem::new()
    }
}

impl FakeSystem {
    /// A machine of 16 GiB, at normal pressure, with 100 GiB free and the current process running.
    pub fn new() -> FakeSystem {
        let mut processes = HashMap::new();
        processes.insert(
            std::process::id(),
            ProcessInfo {
                started: 1,
                footprint: Some(1 << 20),
            },
        );
        FakeSystem {
            state: Arc::new(Mutex::new(SystemState {
                reading: Reading {
                    volume: Some(1),
                    memory_total: 16 << 30,
                    pressure: Pressure::Normal,
                    disk_available: 100 << 30,
                },
                processes,
                volumes: HashMap::new(),
                fail: None,
            })),
        }
    }

    /// Set which device and available bytes an existing path resolves to.
    pub fn set_volume(&self, path: &str, device: u64, available: u64) {
        lock(&self.state)
            .volumes
            .insert(path.into(), (device, available));
    }

    /// Sets what the next readings find.
    pub fn set_reading(&self, reading: Reading) {
        lock(&self.state).reading = reading;
    }

    /// Sets the memory pressure.
    pub fn set_pressure(&self, pressure: Pressure) {
        lock(&self.state).reading.pressure = pressure;
    }

    /// Starts a process with this id and start time, or replaces the one that had the id.
    pub fn start_process(&self, pid: u32, started: u64) {
        lock(&self.state).processes.insert(
            pid,
            ProcessInfo {
                started,
                footprint: None,
            },
        );
    }

    /// Change the memory reading without changing the identity of a running process.
    pub fn set_footprint(&self, pid: u32, bytes: Option<u64>) {
        lock(&self.state)
            .processes
            .get_mut(&pid)
            .expect("start the process before setting its footprint")
            .footprint = bytes;
    }

    /// Ends the process with this id.
    pub fn end_process(&self, pid: u32) {
        lock(&self.state).processes.remove(&pid);
    }

    /// Makes every later reading fail with `error`, or succeed again with `None`.
    pub fn fail_with(&self, error: Option<Error>) {
        lock(&self.state).fail = error;
    }
}

impl System for FakeSystem {
    fn measure_at(&self, path: Option<&std::path::Path>) -> Result<Reading, Error> {
        let mut reading = self.measure()?;
        if let Some(path) = path {
            let state = lock(&self.state);
            let &(device, bytes) = state
                .volumes
                .get(path)
                .ok_or_else(|| Error::InvalidRequest("unknown volume".into()))?;
            reading.volume = Some(device);
            reading.disk_available = bytes;
        }
        Ok(reading)
    }

    fn measure(&self) -> Result<Reading, Error> {
        let state = lock(&self.state);
        match &state.fail {
            Some(error) => Err(error.clone()),
            None => Ok(state.reading),
        }
    }

    fn find_process(&self, pid: u32) -> Result<Option<ProcessInfo>, Error> {
        let state = lock(&self.state);
        match &state.fail {
            Some(error) => Err(error.clone()),
            None => Ok(state.processes.get(&pid).copied()),
        }
    }
}

fn new_permit(name: &str, class: Class, memory: u64, holder: Holder) -> NewPermit {
    NewPermit {
        volume: None,
        consumer: Consumer::parse(name).expect("a valid name"),
        class,
        cost: Cost::new(memory, memory / 2),
        holder,
    }
}

/// The contract of a ledger. `make` gives an empty ledger each time it is called; the contract
/// panics, naming the rule, on the first one the ledger breaks.
pub fn ledger_contract<L: Ledger>(make: impl Fn() -> L) {
    let pid = std::process::id();
    let lock_holder = Holder::Lock { pid };
    let process_holder = Holder::Process { pid, started: 7 };

    // An empty ledger has no entries.
    let ledger = make();
    assert!(
        ledger.begin().unwrap().entries().unwrap().is_empty(),
        "a new ledger is empty"
    );

    // A held permit is written as given, with a fresh id and a later sequence, and its lock is held.
    let ledger = make();
    let mut session = ledger.begin().unwrap();
    let (first, first_hold) = session
        .hold(new_permit("alpha", Class::Real, 100, lock_holder))
        .unwrap();
    let (second, second_hold) = session
        .hold(new_permit("beta", Class::Speculative, 200, lock_holder))
        .unwrap();
    assert_ne!(first.id, second.id, "every permit has its own id");
    assert!(
        second.seq > first.seq,
        "a later permit has a larger sequence"
    );
    assert_eq!(first.consumer.as_str(), "alpha");
    assert_eq!(first.class, Class::Real);
    assert_eq!(first.cost, Cost::new(100, 50));
    assert_eq!(first.holder, lock_holder);
    let entries = session.entries().unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(
        entries[0].record, first,
        "entries come oldest first, as written"
    );
    assert!(
        entries.iter().all(|e| e.lock_held),
        "a permit's lock is held by its holder"
    );
    drop(session);

    // Releasing a hold removes its permit and no other; a second release of the same id is no error.
    first_hold.release().unwrap();
    let mut session = ledger.begin().unwrap();
    let left: Vec<PermitId> = session
        .entries()
        .unwrap()
        .into_iter()
        .map(|e| e.record.id)
        .collect();
    assert_eq!(
        left,
        vec![second.id.clone()],
        "release removes its own permit only"
    );
    drop(session);

    // A permit bound to a process is written with its holder, and its lock is not held.
    let mut session = ledger.begin().unwrap();
    let bound = session
        .record(new_permit("gamma", Class::Real, 300, process_holder))
        .unwrap();
    assert_eq!(bound.holder, process_holder);
    let entry = session
        .entries()
        .unwrap()
        .into_iter()
        .find(|e| e.record.id == bound.id)
        .expect("the bound permit is listed");
    assert!(!entry.lock_held, "a permit bound to a process has no lock");
    assert!(bound.seq > second.seq, "sequence keeps rising");

    // Remove says whether the permit was there.
    assert!(
        session.remove(&bound.id).unwrap(),
        "remove finds the permit"
    );
    assert!(
        !session.remove(&bound.id).unwrap(),
        "a second remove finds nothing"
    );
    assert!(session.remove(&second.id).unwrap());
    assert!(
        session.entries().unwrap().is_empty(),
        "every permit removed"
    );
    drop(session);

    // A hold whose permit was removed by someone else releases without error.
    second_hold.release().unwrap();

    // Clear removes every permit, of both kinds, and says how many there were.
    let mut session = ledger.begin().unwrap();
    let (_, held) = session
        .hold(new_permit("delta", Class::Real, 100, lock_holder))
        .unwrap();
    session
        .record(new_permit("epsilon", Class::Real, 100, process_holder))
        .unwrap();
    assert_eq!(session.clear().unwrap(), 2, "clear counts what it removed");
    assert!(session.entries().unwrap().is_empty(), "clear removes all");
    assert_eq!(session.clear().unwrap(), 0, "a second clear finds nothing");
    drop(session);
    held.release().unwrap();
}

/// The contract of a system, read on the machine it runs on: memory and free disk are positive, the
/// current process is found with a stable start time, and an id no process has is not found.
pub fn system_contract(system: &impl System) {
    let reading = system.measure().unwrap();
    assert!(reading.memory_total > 0, "the machine has memory");
    assert!(reading.disk_available > 0, "the volume has free space");
    let me = std::process::id();
    let first = system
        .find_process(me)
        .unwrap()
        .expect("the current process is found");
    let again = system.find_process(me).unwrap().expect("found again");
    assert!(first.started > 0, "a start time is read");
    assert_eq!(first.started, again.started, "the start time is stable");
    assert_eq!(
        system.find_process(UNUSED_PID).unwrap(),
        None,
        "an id no process has is not found"
    );
}

/// A process id that no process has on the systems `poet-budget` supports.
pub const UNUSED_PID: u32 = 2_000_000_000;
