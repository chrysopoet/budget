//! The port to the machine: its memory, its memory pressure, its free disk, and its processes.

use crate::Error;

/// How hard the operating system is working to find memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Pressure {
    /// Memory is available.
    Normal,
    /// The system is compressing or swapping memory. Speculative requests are refused.
    Warn,
    /// The system is short of memory. Every request is refused, with the speculative permits to drop.
    Critical,
}

impl Pressure {
    /// The level's name: `normal`, `warn` or `critical`.
    pub fn as_str(self) -> &'static str {
        match self {
            Pressure::Normal => "normal",
            Pressure::Warn => "warn",
            Pressure::Critical => "critical",
        }
    }
}

/// One reading of the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reading {
    /// Device holding the measured space, if the adapter identifies volumes.
    pub volume: Option<u64>,
    /// Bytes of physical memory.
    pub memory_total: u64,
    /// The memory pressure now.
    pub pressure: Pressure,
    /// Bytes of disk free for an ordinary program on the volume of the work, now. Space the system
    /// could purge on demand is not counted.
    pub disk_available: u64,
}

/// What the system says of one running process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessInfo {
    /// When the process started, in microseconds since the Unix epoch. With the process id, it names
    /// one process: a new process that reuses the id has another start time.
    pub started: u64,
    /// The memory the system charges to the process, in bytes, when it can be read.
    pub footprint: Option<u64>,
}

/// The port to the machine.
pub trait System {
    /// Reads the machine's memory, memory pressure and free disk now.
    fn measure(&self) -> Result<Reading, Error>;

    /// Measure the volume at a path. Never silently substitute the default volume.
    fn measure_at(&self, path: Option<&std::path::Path>) -> Result<Reading, Error> {
        match path {
            None => self.measure(),
            Some(_) => Err(Error::UnsupportedSystem),
        }
    }

    /// The process with this id, or `None` when no running process has it. An error means the
    /// answer is not known, and a caller keeps what depends on the process.
    fn find_process(&self, pid: u32) -> Result<Option<ProcessInfo>, Error>;
}

/// A system that cannot be read, for a caller that only releases and clears permits, which needs no
/// reading. Every reading is [`Error::UnsupportedSystem`].
#[derive(Debug, Clone, Copy, Default)]
pub struct NoSystem;

impl System for NoSystem {
    fn measure(&self) -> Result<Reading, Error> {
        Err(Error::UnsupportedSystem)
    }

    fn find_process(&self, _pid: u32) -> Result<Option<ProcessInfo>, Error> {
        Err(Error::UnsupportedSystem)
    }
}
