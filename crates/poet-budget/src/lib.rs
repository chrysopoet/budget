//! `poet-budget` decides whether the next piece of work may start on this machine. Every program
//! that asks shares one budget of memory and disk. A program asks before it starts a unit of work,
//! with what it uses now and what the next units will cost, and gets a permit or a refusal with a
//! constant reason and the permits to drop first. `poet-budget` runs nothing: the caller does the
//! work.
//!
//! The core holds the rules and no I/O. It needs two ports: a [`Ledger`] of the permits, shared by
//! every process on the machine, and a [`System`] that reads the machine's memory, memory pressure
//! and free disk. The adapters are other crates: a file ledger and a macOS system.
//!
//! # Quick start
//!
//! ```
//! use poet_budget::{Admission, Budget, BudgetSpec, Class, Consumer, Cost, Request};
//! use poet_budget_fs::FileLedger;
//! use poet_budget_testkit::FakeSystem;
//!
//! fn main() -> Result<(), poet_budget::Error> {
//!     // A ledger of its own, and a stand-in for the machine. A program on macOS takes
//!     // `poet_budget_fs::Place::here()?.ledger()` and `poet_budget_macos::MacSystem::new(home)?`.
//!     let dir = std::env::temp_dir().join(format!("poet-budget-quick-start-{}", std::process::id()));
//!     let budget = Budget::new(FileLedger::at(&dir), FakeSystem::new(), BudgetSpec::default());
//!
//!     let each = Cost::new(512 << 20, 0); // 512 MiB of memory, no disk
//!     let request = Request::new(Consumer::parse("indexer")?, Class::Real, each);
//!     match budget.admit(&request)? {
//!         Admission::Admitted(permit) => {
//!             println!("admitted as {}", permit.id());
//!             permit.release()?; // or let it drop
//!         }
//!         Admission::Refused(refusal) => println!("refused: {}", refusal.reason.code()),
//!     }
//!     std::fs::remove_dir_all(&dir).ok();
//!     Ok(())
//! }
//! ```
#![warn(missing_docs)]

mod budget;
pub mod burst;
mod decide;
pub mod device;
mod error;
mod inspect;
mod ledger;
pub mod power;
pub mod replay;
mod request;
mod spec;
mod system;
pub mod thermal;
pub mod units;
pub mod wave;

pub use budget::{Admission, Budget, Dispatch, Permit, PermitStatus, Status, Wait};
pub use decide::{Reason, Refusal};
pub use error::Error;
pub use inspect::{Footprint, Inspection, Life, Observed, Preview};
pub use ledger::{Entry, Hold, Holder, Ledger, NewPermit, PermitId, Record, Selection, Session};
pub use request::{Class, Consumer, Cost, Request};
pub use spec::{Amount, BudgetSpec, Field, ResolvedBudget};
pub use system::{NoSystem, Pressure, ProcessInfo, Reading, System};
