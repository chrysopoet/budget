# poet-budget-linux

Pass `LinuxSystem::new(home)?` to `poet_budget::Budget` on Linux. Use one ledger per
machine with a common PID namespace, clock and resource scope. The
adapter requires procfs, PSI and a cgroup v2 mount at /sys/fs/cgroup.
It checks visible ancestors for tighter memory limits. Ancestors hidden
by the namespace are outside the reading. Missing pressure data fails
the decision. A missing memory.max means no local ceiling at that level.

The maximum pressure across scopes wins. [Kernel PSI](https://docs.kernel.org/accounting/psi.html)
reports the share of time when some or all active work stalls. The ten-second
averages trigger warning at 10% some and critical at 25% full. See the
[calibration](measurements/pressure/README.md) for what those cutoffs cover.
The adapter reads [cgroup limits](https://docs.kernel.org/admin-guide/cgroup-v2.html)
without changing them.

The process identity combines the boot epoch and [start ticks](https://man7.org/linux/man-pages/man5/proc_pid_stat.5.html).
Clock adjustments and PID reuse in one tick can confuse this identity.
RSS is approximate and can count shared pages more than once. A hidden
process without confirmed absence remains uncertain. Volume ID and free
space come from one descriptor. The native contract and CLI tests run
with `cargo test -p poet-budget-linux -p poet-budget-cli` on a Linux system with
readable pressure data and enough spare capacity for admission.
