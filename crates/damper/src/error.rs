//! Why an operation failed. Each case is one outcome a caller can act on. The text is for people and
//! names no command or flag. A refusal to admit is not an error: it is an answer ([`crate::Refusal`]).

use std::fmt;

/// Why an operation failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The request cannot be decided: a bad consumer name or class, no units, or a cost too large to
    /// count. The detail says which.
    InvalidRequest(String),
    /// A budget setting cannot be read or makes no sense, such as a reserve larger than its budget.
    /// The detail names the setting and where it came from.
    InvalidBudget(String),
    /// No permit has this id: it was released, or its holder ended and it was freed.
    NoSuchPermit(String),
    /// No running process has this id, so no permit can be bound to it.
    NoSuchProcess(u32),
    /// damper cannot read this operating system yet. Only macOS has an adapter.
    UnsupportedSystem,
    /// Another process kept the ledger locked for longer than the wait allows.
    LedgerBusy,
    /// A record in the ledger cannot be read. Clearing the ledger removes it.
    LedgerCorrupt {
        /// The record that cannot be read.
        path: String,
        /// What is wrong with it.
        detail: String,
    },
    /// A reading of the machine failed, so nothing is decided on a guess.
    SystemUnreadable {
        /// What could not be read, such as `kern.memorystatus_vm_pressure_level`.
        what: String,
        /// The system's words.
        detail: String,
    },
    /// The home directory cannot be found, so neither can damper's data.
    NoHome,
    /// The ledger's files cannot be read or written.
    Unusable {
        /// The path that could not be used.
        path: String,
        /// The system's words.
        detail: String,
    },
}

impl Error {
    /// The error for a path that could not be read or written.
    pub fn unusable(path: impl fmt::Display, error: impl fmt::Display) -> Error {
        Error::Unusable {
            path: path.to_string(),
            detail: error.to_string(),
        }
    }

    /// The error for a reading of the machine that failed.
    pub fn unreadable(what: impl fmt::Display, error: impl fmt::Display) -> Error {
        Error::SystemUnreadable {
            what: what.to_string(),
            detail: error.to_string(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRequest(detail) => write!(f, "invalid request: {detail}"),
            Self::InvalidBudget(detail) => write!(f, "invalid budget: {detail}"),
            Self::NoSuchPermit(id) => write!(f, "no permit has the id '{id}'"),
            Self::NoSuchProcess(pid) => write!(f, "no running process has the id {pid}"),
            Self::UnsupportedSystem => write!(
                f,
                "this operating system is not supported yet; only macOS can be read"
            ),
            Self::LedgerBusy => write!(f, "the ledger of permits stayed locked by another process"),
            Self::LedgerCorrupt { path, detail } => {
                write!(f, "a permit record cannot be read: {path}: {detail}")
            }
            Self::SystemUnreadable { what, detail } => {
                write!(f, "cannot read {what} from the system: {detail}")
            }
            Self::NoHome => write!(f, "cannot find the home directory"),
            Self::Unusable { path, detail } => write!(f, "cannot use {path}: {detail}"),
        }
    }
}

impl std::error::Error for Error {}
