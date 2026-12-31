use crate::parse;
use poet_budget::{Error, Pressure, ProcessInfo, Reading, System};
use std::fs;
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};

/// Read the caller's visible machine and cgroup v2 limits on each decision.
pub struct LinuxSystem {
    volume: PathBuf,
    ticks: u64,
    page: u64,
}

fn failed(what: &str, detail: impl ToString) -> Error {
    Error::SystemUnreadable {
        what: what.into(),
        detail: detail.to_string(),
    }
}

fn read(path: &Path) -> Result<String, Error> {
    fs::read_to_string(path).map_err(|e| failed(&path.display().to_string(), e))
}

fn sysconf(key: libc::c_int) -> Result<u64, Error> {
    // SAFETY: callers supply valid Linux sysconf selectors with no pointers.
    let result = unsafe { libc::sysconf(key) };
    if result > 0 {
        Ok(result as u64)
    } else {
        Err(failed("sysconf", "missing clock or page size"))
    }
}

impl LinuxSystem {
    /// Select the default volume. Disk readings use an open descriptor.
    pub fn new(volume: impl Into<PathBuf>) -> Result<Self, Error> {
        Ok(Self {
            volume: volume.into(),
            ticks: sysconf(libc::_SC_CLK_TCK)?,
            page: sysconf(libc::_SC_PAGESIZE)?,
        })
    }
}

fn disk(path: &Path) -> io::Result<(u64, u64)> {
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_PATH)
        .open(path)?;
    let mut stat = std::mem::MaybeUninit::uninit();
    // SAFETY: the live descriptor and output buffer last through the call.
    if unsafe { libc::fstatvfs(file.as_raw_fd(), stat.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: fstatvfs succeeded and initialized the record.
    let stat = unsafe { stat.assume_init() };
    let bytes = (stat.f_bavail as u128) * (stat.f_frsize as u128);
    let available = u64::try_from(bytes).map_err(io::Error::other)?;
    Ok((file.metadata()?.dev(), available))
}

fn pressure(path: &Path) -> Result<Pressure, Error> {
    parse::pressure(&read(path)?).ok_or_else(|| failed("memory PSI", "invalid avg10"))
}

fn number(path: &str, prefix: &str) -> Result<u64, Error> {
    read(Path::new(path))?
        .lines()
        .find_map(|line| {
            line.strip_prefix(prefix)?
                .split_whitespace()
                .next()?
                .parse()
                .ok()
        })
        .ok_or_else(|| failed(path, prefix))
}

fn memory() -> Result<(u64, Pressure), Error> {
    let mut bytes = number("/proc/meminfo", "MemTotal:")?
        .checked_mul(1024)
        .ok_or_else(|| failed("MemTotal", "overflow"))?;
    let mut level = pressure(Path::new("/proc/pressure/memory"))?;
    let groups = read(Path::new("/proc/self/cgroup"))?;
    let group = groups
        .lines()
        .find_map(|line| line.strip_prefix("0::/"))
        .ok_or_else(|| failed("cgroup", "need a unified v2 hierarchy"))?;
    let mut dir = PathBuf::from("/sys/fs/cgroup");
    for component in Path::new(group).components() {
        let Component::Normal(name) = component else {
            return Err(failed("cgroup", "outside visible hierarchy"));
        };
        dir.push(name);
    }
    // A namespace root can itself be limited. The real root has no memory.max.
    for path in dir
        .ancestors()
        .take_while(|p| p.starts_with("/sys/fs/cgroup"))
    {
        level = level.max(pressure(&path.join("memory.pressure"))?);
        match fs::read_to_string(path.join("memory.max")) {
            Ok(raw) if raw.trim() == "max" => (),
            Ok(raw) => bytes = bytes.min(raw.trim().parse().map_err(|e| failed("memory.max", e))?),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(failed("memory.max", e)),
        }
    }
    Ok((bytes, level))
}

impl System for LinuxSystem {
    fn measure(&self) -> Result<Reading, Error> {
        self.measure_at(None)
    }

    fn measure_at(&self, path: Option<&Path>) -> Result<Reading, Error> {
        let (device, disk_available) =
            disk(path.unwrap_or(&self.volume)).map_err(|e| failed("statvfs", e))?;
        let (memory_total, pressure) = memory()?;
        Ok(Reading {
            volume: Some(device),
            disk_available,
            memory_total,
            pressure,
        })
    }

    fn find_process(&self, pid: u32) -> Result<Option<ProcessInfo>, Error> {
        let stat = match fs::read(format!("/proc/{pid}/stat")) {
            Ok(stat) => stat,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                // A restricted procfs can hide live processes. Only ESRCH confirms absence.
                // SAFETY: signal zero tests existence without delivering a signal.
                if pid > 0
                    && pid <= i32::MAX as u32
                    && unsafe { libc::kill(pid as i32, 0) } < 0
                    && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
                {
                    return Ok(None);
                }
                return Err(failed("process visibility", e));
            }
            Err(e) => return Err(failed("process stat", e)),
        };
        let boot = number("/proc/stat", "btime ")?;
        parse::process(&stat, boot, self.ticks, self.page)
            .map(Some)
            .ok_or_else(|| failed("process stat", "invalid fields"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_contract_and_selected_volume() {
        let system = LinuxSystem::new("/tmp").unwrap();
        poet_budget_testkit::system_contract(&system);
        let reading = system.measure_at(Some(Path::new("/proc"))).unwrap();
        assert_eq!(reading.volume, Some(fs::metadata("/proc").unwrap().dev()));
        assert!(system
            .measure_at(Some(Path::new("/proc/0/nonexistent")))
            .is_err());
    }
}
