//! What `poet-budget` reads from files that any program of the user may write, on generated input:
//! a permit record or a config file that is random or mutated is read, or refused with its error,
//! never a panic.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::OnceLock;

use poet_budget::{
    Admission, Amount, BudgetSpec, Class, Consumer, Cost, Damper, Error, Field, Request,
};
use poet_budget_fs::{read_budget_with, FileLedger, Place};
use poet_budget_testkit::FakeSystem;
use proptest::collection::vec;
use proptest::prelude::*;

const GIB: u64 = 1 << 30;

/// A new, empty folder of this test run, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "poet-budget-untrusted-{name}-{}-{}",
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

fn damper_at(dir: &Path) -> Damper<FileLedger, FakeSystem> {
    let mut spec = BudgetSpec::default();
    spec.set(Field::Memory, Amount::Bytes(4 * GIB));
    spec.set(Field::MemoryReserve, Amount::Bytes(0));
    Damper::new(FileLedger::at(dir), FakeSystem::new(), spec)
}

/// The text of a permit file the ledger wrote itself.
fn good_record() -> &'static str {
    static GOOD: OnceLock<String> = OnceLock::new();
    GOOD.get_or_init(|| {
        let scratch = Scratch::new("good");
        let damper = damper_at(scratch.path());
        let request = Request::new(
            Consumer::parse("indexer").unwrap(),
            Class::Speculative,
            Cost::new(GIB, 1 << 20),
        );
        let Admission::Admitted(_permit) = damper.admit(&request).unwrap() else {
            panic!("the first permit was refused");
        };
        let permits = scratch.path().join("permits");
        let file = std::fs::read_dir(&permits)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| path.extension().is_some_and(|ext| ext == "json"))
            .expect("the ledger wrote a permit file");
        std::fs::read_to_string(file).unwrap()
    })
}

/// A ledger with `bytes` as one permit file lists or refuses it as corrupt, and `clear` empties it.
fn read_record(bytes: &[u8]) -> Result<(), TestCaseError> {
    let scratch = Scratch::new("record");
    let damper = damper_at(scratch.path());
    damper.list().unwrap();
    std::fs::write(scratch.path().join("permits").join("x.json"), bytes).unwrap();
    match damper.list() {
        Ok(_) | Err(Error::LedgerCorrupt { .. }) => {}
        Err(other) => return Err(TestCaseError::fail(format!("{other:?}"))),
    }
    damper.clear().unwrap();
    prop_assert!(damper.list().unwrap().permits.is_empty());
    Ok(())
}

/// A config file of `text` gives a budget or an invalid budget.
fn read_config(text: &str) -> Result<(), TestCaseError> {
    let scratch = Scratch::new("config");
    let place = Place::for_home(scratch.path());
    std::fs::create_dir_all(place.root()).unwrap();
    std::fs::write(place.config(), text).unwrap();
    match read_budget_with(&place, &[], |_| None) {
        Ok(_) | Err(Error::InvalidBudget(_)) => Ok(()),
        Err(other) => Err(TestCaseError::fail(format!("{other:?}"))),
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    /// Any bytes in a permit file are read or refused as corrupt, never a panic.
    #[test]
    fn any_bytes_in_a_permit_file_are_read_or_refused(bytes in vec(any::<u8>(), 0..512)) {
        read_record(&bytes)?;
    }

    /// A permit file the ledger wrote, cut and given other text, reaches the field checks and is
    /// read or refused as corrupt.
    #[test]
    fn a_mutated_permit_file_is_read_or_refused(at in 0usize..4096, cut in 0usize..8, text in "\\PC{0,12}") {
        let good = good_record();
        let at = at % (good.len() + 1);
        let end = (at + cut).min(good.len());
        let mut bytes = good.as_bytes()[..at].to_vec();
        bytes.extend_from_slice(text.as_bytes());
        bytes.extend_from_slice(&good.as_bytes()[end..]);
        read_record(&bytes)?;
    }

    /// Any config file gives a budget or an invalid budget, never a panic.
    #[test]
    fn any_config_file_is_read_or_refused(text in "\\PC{0,200}") {
        read_config(&text)?;
    }

    /// A config file of settings with values of every kind gives a budget or an invalid budget.
    #[test]
    fn a_setting_of_any_value_is_read_or_refused(
        key in "(memory|memory_reserve|disk|disk_reserve|memroy)",
        value in "(\"\\PC{0,12}\"|-?[0-9]{1,22}|true|\\[\\]|1\\.5|\\{\\})",
    ) {
        read_config(&format!("{key} = {value}\n"))?;
    }
}
