# damper-macos

The macOS machine for damper: `MacSystem`, the `System` port read from the kernel. It depends on [`damper`](../damper/README.md), and on `libc` on macOS only ([ADR xnuu](../../docs/adr/2026-12-16-002606-xnuu-damper-one-machine-wide-budget-of-memory-and-disk-with-permi.md)).

## Use

```rust
let system = damper_macos::MacSystem::new(&home)?;   // free disk is read on the volume of `home`
let damper = damper::Damper::new(ledger, system, spec);
```

On any other system, `MacSystem::new` is `Error::UnsupportedSystem`, so a caller learns it at once, and the crate still builds there.

## What it reads

| Reading | From |
|---|---|
| Physical memory | `sysctlbyname("hw.memsize")` |
| Memory pressure | `sysctlbyname("kern.memorystatus_vm_pressure_level")`: 1 normal, 2 warn, 4 critical; another value is `SystemUnreadable` |
| Free disk | `fstatfs` reads `f_bavail × f_bsize` on the descriptor used to identify the device. Only space currently free for an unprivileged writer counts. |
| Whether a process runs, and since when | `proc_pidinfo(PROC_PIDTBSDINFO)`: a process that is gone or a zombie is not running; its start time tells a reused pid apart |
| A process's footprint | `proc_pid_rusage(RUSAGE_INFO_V2)`: `ri_phys_footprint`, the memory the system charges the process |

## Test

The crate's own tests run the system contract of [`damper-testkit`](../damper-testkit/README.md) against the real machine, check that a process that ended is not found, and, on another system, that it is refused as unsupported.
