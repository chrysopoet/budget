//! The file adapter of `poet-budget`. It owns `poet-budget`'s folder, `~/.chrysopoet/budget/`: the
//! ledger of permits that every process on the machine shares ([`FileLedger`]), and the budget
//! settings in `config.toml` ([`read_budget`]).
//!
//! The ledger is a folder. A `lock` file in it is locked for the length of each transaction, so one
//! process changes the ledger at a time. Each permit is a JSON file, written whole under a temporary
//! name and then renamed. A permit held by a lock has a second file, `<id>.lock`, that its process
//! keeps locked; the system lets go of that lock when the process ends, however it ends, and the next
//! transaction finds the lock free and removes the permit.
#![warn(missing_docs)]

mod config;
mod ledger;

pub use config::{read_budget, read_budget_with, CONFIG_FILE, ENV_PREFIX};
pub use ledger::{FileHold, FileLedger, FileSession, WAIT};

use std::path::{Path, PathBuf};

use poet_budget::Error;

/// Where `poet-budget` keeps its data: a folder named `budget` in the products' data folder of a
/// home directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    root: PathBuf,
}

impl Place {
    /// `poet-budget`'s folder in this home directory: `<home>/.chrysopoet/budget`.
    pub fn for_home(home: &Path) -> Place {
        Place {
            root: home.join(".chrysopoet").join("budget"),
        }
    }

    /// `poet-budget`'s folder in the user's home directory.
    pub fn here() -> Result<Place, Error> {
        match std::env::home_dir() {
            Some(home) if !home.as_os_str().is_empty() => Ok(Place::for_home(&home)),
            _ => Err(Error::NoHome),
        }
    }

    /// The home directory containing this folder.
    pub fn home(&self) -> &Path {
        self.root
            .parent()
            .and_then(Path::parent)
            .unwrap_or(&self.root)
    }

    /// The folder.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The ledger of permits, in the folder `ledger`.
    pub fn ledger(&self) -> FileLedger {
        FileLedger::at(self.root.join("ledger"))
    }

    /// The config file, which may not exist.
    pub fn config(&self) -> PathBuf {
        self.root.join(CONFIG_FILE)
    }
}
