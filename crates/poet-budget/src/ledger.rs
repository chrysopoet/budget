//! The port to the ledger: the permits every process on the machine holds, shared between them.

use std::fmt;

use crate::{Class, Consumer, Cost, Error};

/// The longest permit id.
pub const MAX_PERMIT_ID_LEN: usize = 32;

/// The id of a permit: 1 to 32 lowercase ASCII letters and digits. The ledger gives it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PermitId(String);

impl PermitId {
    /// The id of a text, if it can be one. A ledger may use an id in a file name, so nothing else
    /// passes.
    pub fn parse(text: &str) -> Result<PermitId, Error> {
        let ok = !text.is_empty()
            && text.len() <= MAX_PERMIT_ID_LEN
            && text
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
        if ok {
            Ok(PermitId(text.to_string()))
        } else {
            Err(Error::NoSuchPermit(text.to_string()))
        }
    }

    /// The id.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PermitId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What keeps a permit alive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Holder {
    /// A lock that the holding process keeps open. The system lets go of the lock when the process
    /// ends, however it ends, and the permit is freed.
    Lock {
        /// The process that holds the lock, for people to read.
        pid: u32,
    },
    /// The life of a process. The permit is freed when no process has this id and start time.
    Process {
        /// The process id.
        pid: u32,
        /// When it started, as [`crate::ProcessInfo::started`] gives it.
        started: u64,
    },
}

impl Holder {
    /// The process id of the holder.
    pub fn pid(&self) -> u32 {
        match *self {
            Holder::Lock { pid } | Holder::Process { pid, .. } => pid,
        }
    }
}

/// A permit to be written into the ledger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewPermit {
    /// Device charged for disk, when known.
    pub volume: Option<u64>,
    /// Who holds it.
    pub consumer: Consumer,
    /// How much its work matters.
    pub class: Class,
    /// What it holds of the budget.
    pub cost: Cost,
    /// What keeps it alive.
    pub holder: Holder,
}

/// A permit in the ledger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    /// Device charged for disk. Unscoped records count on every volume.
    pub volume: Option<u64>,
    /// Its id.
    pub id: PermitId,
    /// Who holds it.
    pub consumer: Consumer,
    /// How much its work matters.
    pub class: Class,
    /// What it holds of the budget.
    pub cost: Cost,
    /// What keeps it alive.
    pub holder: Holder,
    /// Its place in the order permits were given: a later permit has a larger number.
    pub seq: u64,
}

impl Record {
    /// Memory is shared by all volumes. An unscoped record (`volume: None`) stays charged.
    pub(crate) fn cost_on(&self, volume: Option<u64>) -> Cost {
        match (self.volume, volume) {
            (Some(held), Some(requested)) if held != requested => Cost::new(self.cost.memory, 0),
            _ => self.cost,
        }
    }
}

/// A permit as the ledger finds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The permit.
    pub record: Record,
    /// For a permit held by a lock, whether a process holds the lock now. False for any other.
    pub lock_held: bool,
}

/// The ledger of permits, shared by every process on the machine.
pub trait Ledger {
    /// What keeps a lock-held permit alive in its holder's process.
    type Hold: Hold;
    /// A transaction on the ledger.
    type Session<'a>: Session<Hold = Self::Hold>
    where
        Self: 'a;

    /// Starts a transaction. No other process or thread changes the ledger until it is dropped. When
    /// another keeps it for too long, the error is [`Error::LedgerBusy`].
    fn begin(&self) -> Result<Self::Session<'_>, Error>;
}

/// The complete selection for inspection or conditional clearing.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Selection {
    /// Readable permits, oldest first.
    pub entries: Vec<Entry>,
    /// Unreadable file names and change markers. Never interpret a marker as a permit id.
    pub unreadable: Vec<(String, u64)>,
}

/// A transaction on the ledger: every change it makes, and every entry it reads, are seen by no one
/// else until it ends.
pub trait Session {
    /// What keeps a lock-held permit alive.
    type Hold: Hold;

    /// Every permit in the ledger, oldest first.
    fn entries(&mut self) -> Result<Vec<Entry>, Error>;

    /// Read every permit without cleanup. Adapters whose entries perform maintenance must override.
    fn inspect(&mut self) -> Result<Selection, Error> {
        Ok(Selection {
            entries: self.entries()?,
            unreadable: Vec::new(),
        })
    }

    /// Writes a permit held by a lock of this process, and returns the lock. `permit.holder` must be
    /// [`Holder::Lock`].
    fn hold(&mut self, permit: NewPermit) -> Result<(Record, Self::Hold), Error>;

    /// Writes a permit held by the life of a process. `permit.holder` must be [`Holder::Process`].
    fn record(&mut self, permit: NewPermit) -> Result<Record, Error>;

    /// Removes a permit. Whether it was there.
    fn remove(&mut self, id: &PermitId) -> Result<bool, Error>;

    /// Removes every permit, including one that cannot be read. How many there were.
    fn clear(&mut self) -> Result<usize, Error>;
}

/// The lock that keeps a permit alive in its holder's process.
pub trait Hold: Send + 'static {
    /// Removes the permit from the ledger and lets go of the lock. A permit already removed is no
    /// error.
    fn release(self) -> Result<(), Error>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permit_ids_are_short_lowercase_letters_and_digits() {
        assert!(PermitId::parse("k3x9a0").is_ok());
        assert!(PermitId::parse(&"a".repeat(32)).is_ok());
        for bad in ["", "A1", "a-1", "../x", "a.json", &"a".repeat(33)] {
            assert!(
                matches!(PermitId::parse(bad), Err(Error::NoSuchPermit(_))),
                "{bad}"
            );
        }
    }
}
