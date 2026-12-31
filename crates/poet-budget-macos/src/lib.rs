//! The macOS adapter of `poet-budget`: [`MacSystem`] reads the machine from the kernel.
//!
//! | Reading | From |
//! |---|---|
//! | Physical memory | the `hw.memsize` sysctl |
//! | Memory pressure | the `kern.memorystatus_vm_pressure_level` sysctl: 1 normal, 2 warn, 4 critical |
//! | Free disk | `fstatfs` on the same descriptor as the device ID, excluding space APFS could purge |
//! | A process and its start time | `proc_pidinfo` with `PROC_PIDTBSDINFO`; a zombie counts as ended |
//! | A process's memory | `phys_footprint` from `proc_pid_rusage`, when the system lets it be read |
//!
//! On any other system, [`MacSystem::new`] refuses with [`poet_budget::Error::UnsupportedSystem`],
//! so a program built there says so instead of failing in another way.
#![warn(missing_docs)]

use std::path::PathBuf;

use poet_budget::{Error, ProcessInfo, Reading, System};

#[cfg(target_os = "macos")]
mod wait;
#[cfg(target_os = "macos")]
pub use wait::MacWait;

/// The machine, read from the macOS kernel. Free disk is read on the volume of one path.
#[derive(Debug, Clone)]
pub struct MacSystem {
    volume: PathBuf,
}

impl MacSystem {
    /// The machine, with free disk read on the volume that holds `volume`, which must exist. On a
    /// system other than macOS, [`Error::UnsupportedSystem`].
    pub fn new(volume: impl Into<PathBuf>) -> Result<MacSystem, Error> {
        if cfg!(target_os = "macos") {
            Ok(MacSystem {
                volume: volume.into(),
            })
        } else {
            Err(Error::UnsupportedSystem)
        }
    }
}

#[cfg(target_os = "macos")]
impl System for MacSystem {
    fn measure(&self) -> Result<Reading, Error> {
        self.measure_at(None)
    }

    fn measure_at(&self, path: Option<&std::path::Path>) -> Result<Reading, Error> {
        let (device, disk_available) = mac::disk(path.unwrap_or(&self.volume))?;
        Ok(Reading {
            volume: Some(device),
            memory_total: mac::memory_total()?,
            pressure: mac::pressure()?,
            disk_available,
        })
    }

    fn find_process(&self, pid: u32) -> Result<Option<ProcessInfo>, Error> {
        mac::find_process(pid)
    }
}

#[cfg(not(target_os = "macos"))]
impl System for MacSystem {
    fn measure(&self) -> Result<Reading, Error> {
        let _ = &self.volume;
        Err(Error::UnsupportedSystem)
    }

    fn find_process(&self, _pid: u32) -> Result<Option<ProcessInfo>, Error> {
        Err(Error::UnsupportedSystem)
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::CString;
    use std::io;
    use std::mem::{size_of, MaybeUninit};
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    use std::path::Path;

    use poet_budget::{Error, Pressure, ProcessInfo};

    /// The sysctl that gives the memory pressure level.
    const PRESSURE: &str = "kern.memorystatus_vm_pressure_level";

    /// Reads a sysctl of a fixed size by name.
    fn sysctl<T: Copy + Default>(name: &str) -> Result<T, Error> {
        let c_name = CString::new(name).expect("a name without NUL");
        let mut value = T::default();
        let mut len = size_of::<T>();
        // SAFETY: `value` is a valid, writable `T` of `len` bytes, and no new value is set.
        let status = unsafe {
            libc::sysctlbyname(
                c_name.as_ptr(),
                (&mut value as *mut T).cast(),
                &mut len,
                std::ptr::null_mut(),
                0,
            )
        };
        if status != 0 {
            return Err(Error::unreadable(name, io::Error::last_os_error()));
        }
        if len != size_of::<T>() {
            return Err(Error::unreadable(
                name,
                format!("{len} bytes, not {}", size_of::<T>()),
            ));
        }
        Ok(value)
    }

    pub fn memory_total() -> Result<u64, Error> {
        sysctl::<u64>("hw.memsize")
    }

    pub fn pressure() -> Result<Pressure, Error> {
        match sysctl::<i32>(PRESSURE)? {
            1 => Ok(Pressure::Normal),
            2 => Ok(Pressure::Warn),
            4 => Ok(Pressure::Critical),
            other => Err(Error::unreadable(
                PRESSURE,
                format!("unknown level {other}"),
            )),
        }
    }

    pub fn disk(volume: &Path) -> Result<(u64, u64), Error> {
        let what = format!("the free disk of {}", volume.display());
        let file = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_EVTONLY)
            .open(volume)
            .map_err(|e| Error::unreadable(&what, e))?;
        let device = file
            .metadata()
            .map_err(|e| Error::unreadable(&what, e))?
            .dev();
        let mut stats = MaybeUninit::<libc::statfs>::zeroed();
        // SAFETY: the file stays open and stats has space for the result.
        let status = unsafe { libc::fstatfs(file.as_raw_fd(), stats.as_mut_ptr()) };
        if status != 0 {
            return Err(Error::unreadable(what, io::Error::last_os_error()));
        }
        // SAFETY: fstatfs succeeded and initialized stats.
        let stats = unsafe { stats.assume_init() };
        Ok((
            device,
            stats.f_bavail.saturating_mul(u64::from(stats.f_bsize)),
        ))
    }

    pub fn find_process(pid: u32) -> Result<Option<ProcessInfo>, Error> {
        let Ok(c_pid) = i32::try_from(pid) else {
            return Ok(None);
        };
        if c_pid <= 0 {
            return Ok(None);
        }
        let Some(started) = start(c_pid)? else {
            return Ok(None);
        };
        let bytes = footprint(c_pid);
        let Some(current) = start(c_pid)? else {
            return Ok(None);
        };
        Ok(Some(ProcessInfo {
            started: current,
            footprint: if started == current { bytes } else { None },
        }))
    }

    fn start(c_pid: i32) -> Result<Option<u64>, Error> {
        let mut info = MaybeUninit::<libc::proc_bsdinfo>::zeroed();
        let size = size_of::<libc::proc_bsdinfo>() as i32;
        // SAFETY: `info` is writable storage of `size` bytes for the flavour asked for.
        let written = unsafe {
            libc::proc_pidinfo(
                c_pid,
                libc::PROC_PIDTBSDINFO,
                0,
                info.as_mut_ptr().cast(),
                size,
            )
        };
        if written != size {
            let error = io::Error::last_os_error();
            return match error.raw_os_error() {
                Some(libc::ESRCH) => Ok(None),
                // A process that ended between the call and its answer gives no error and no bytes.
                Some(0) | None if written <= 0 => Ok(None),
                _ => Err(Error::unreadable(format!("process {c_pid}"), error)),
            };
        }
        // SAFETY: `proc_pidinfo` wrote all `size` bytes.
        let info = unsafe { info.assume_init() };
        if info.pbi_status == libc::SZOMB {
            return Ok(None);
        }
        Ok(Some(
            info.pbi_start_tvsec
                .saturating_mul(1_000_000)
                .saturating_add(info.pbi_start_tvusec),
        ))
    }

    /// The memory the system charges to a process. Another user's process cannot be read.
    fn footprint(pid: i32) -> Option<u64> {
        let mut usage = MaybeUninit::<libc::rusage_info_v2>::zeroed();
        // SAFETY: `usage` is writable storage for the V2 flavour asked for.
        let status =
            unsafe { libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V2, usage.as_mut_ptr().cast()) };
        if status != 0 {
            return None;
        }
        // SAFETY: `proc_pid_rusage` returned 0, so it filled `usage`.
        Some(unsafe { usage.assume_init() }.ri_phys_footprint)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn the_mac_system_passes_the_system_contract() {
        let system = MacSystem::new(std::env::temp_dir()).unwrap();
        poet_budget_testkit::system_contract(&system);
        let me = system.find_process(std::process::id()).unwrap().unwrap();
        assert!(
            me.footprint.is_some_and(|bytes| bytes > 0),
            "its own footprint is read"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_process_that_ended_is_not_found() {
        let mut child = std::process::Command::new("/usr/bin/true").spawn().unwrap();
        let pid = child.id();
        child.wait().unwrap();
        let system = MacSystem::new("/").unwrap();
        assert_eq!(system.find_process(pid).unwrap(), None);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn another_system_is_refused_as_unsupported() {
        assert_eq!(MacSystem::new("/").unwrap_err(), Error::UnsupportedSystem);
    }
}
