//! Native Linux readings from procfs, the unified cgroup hierarchy and statvfs.
#![warn(missing_docs)]

#[cfg(target_os = "linux")]
mod native;
#[cfg(target_os = "linux")]
pub use native::LinuxSystem;

#[cfg(any(test, target_os = "linux"))]
mod parse;
