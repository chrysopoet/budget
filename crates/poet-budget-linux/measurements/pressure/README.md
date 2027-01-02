# Memory stalls under a cgroup throttle

From the repository root run
`poet-eval spec run crates/poet-budget-linux/measurements/pressure/psi.toml`.
The driver starts an ephemeral ARM64 Linux guest with smolvm and Alpine
per observation. It requires cgroup v2 with a delegated memory controller,
PSI and writable tmpfs. No host files are mounted.

Each arm starts the same 48 MiB tmpfs write with a 128 MiB memory.max.
The idle control has no memory.high. Both throttled arms set it to
16 MiB. The partial arm adds an active peer. Sample the cgroup's ten-second
memory averages after five seconds, check a nonempty output file and
zero OOM events, then stop the bounded workload. Completion of the write
is unnecessary. Compare high events and stall ranges across arms.

Project `poet-eval` batch `20261227T091800-bfa9` ran both controls three
times each. Batch `20261227T091850-1bf1` interleaved all three arms three
times each. All 15 completed on Linux 6.18.60. Idle had no stalls or high
events. The active peer arm gave 14.95–16.14% stalls and 102–119 high
events. The throttled writer alone gave 28.99–32.61% and 102 high events.
No OOM events occurred. Some and full tracked each other in these samples.
The rule in the machine-budget ADR separates the three observed ranges. Tests supply
different some and full values. This small fixture cannot establish
optimal thresholds for a real user's workload.
