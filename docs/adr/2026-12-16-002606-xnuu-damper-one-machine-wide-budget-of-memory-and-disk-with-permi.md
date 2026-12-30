+++
id = "chrysopoet/damper/xnuu"
area = "product"

[[claim]]
id = "c24"
text = "Offline device shares account for transfer costs and respect local capacity."
check = "test crates/damper-consumer/tests/devices.rs::weight_by_compute_and_transfer_and_respect_each_bound"

[[claim]]
id = "c25"
text = "A device loss or missing calibration preserves the uncommitted range or refuses it."
check = "test crates/damper-consumer/tests/devices.rs::loss_and_missing_rates_preserve_only_the_remaining_work"

[[claim]]
id = "c26"
text = "Bounded weighted splits match exhaustive placement on small synthetic devices."
check = "test crates/damper-consumer/tests/devices.rs::weighted_partition_matches_exhaustive_placement"

[[claim]]
id = "c1"
text = "Real work may use the reserve and speculative work never does"
check = "test crates/damper/tests/rules.rs::real_work_gets_the_reserve_and_speculation_never_does"

[[claim]]
id = "c2"
text = "Under warn pressure speculative work is refused, and under critical pressure all work is, naming every speculative permit to drop"
check = "test crates/damper/tests/rules.rs::memory_pressure_refuses_speculation_under_warn_and_everything_under_critical"

[[claim]]
id = "c3"
text = "A refusal names the fewest permits of a lower class to drop, newest first"
check = "test crates/damper/tests/rules.rs::the_fewest_lower_class_permits_are_named_newest_first"

[[claim]]
id = "c4"
text = "What a consumer reports using replaces its permits in the total when it is larger"
check = "test crates/damper/tests/rules.rs::what_a_consumer_reports_using_replaces_its_permits_when_larger"

[[claim]]
id = "c5"
text = "A permit bound to a process is freed when the process ends or its id is reused"
check = "test crates/damper/tests/rules.rs::a_permit_bound_to_a_process_is_freed_when_the_process_ends_or_its_id_is_reused"

[[claim]]
id = "c6"
text = "A permit is freed by release, by drop, by its holder ending and by clear"
check = "test crates/damper/tests/rules.rs::a_permit_is_freed_by_release_by_drop_by_its_holder_ending_and_by_clear"

[[claim]]
id = "c7"
text = "A ledger or machine that fails is an error, and nothing is admitted"
check = "test crates/damper/tests/rules.rs::a_failing_ledger_or_machine_is_an_error_and_nothing_is_admitted"

[[claim]]
id = "c8"
text = "The file ledger passes the same ledger contract as the fake"
check = "test crates/damper-fs/tests/fs.rs::the_file_ledger_passes_the_ledger_contract"

[[claim]]
id = "c9"
text = "Concurrent requests from many threads never admit more than the budget"
check = "test crates/damper-fs/tests/fs.rs::concurrent_requests_never_admit_more_than_the_budget"

[[claim]]
id = "c10"
text = "A permit held by a lock is freed when its process is killed"
check = "test crates/damper-fs/tests/fs.rs::a_permit_is_freed_when_its_process_is_killed"

[[claim]]
id = "c11"
text = "A setting comes from a flag, then the environment, then the config file, then the default"
check = "test crates/damper-fs/tests/fs.rs::a_flag_wins_over_the_environment_which_wins_over_the_config_file_which_wins_over_the_default"

[[claim]]
id = "c12"
text = "The macOS adapter passes the system contract on this Mac"
check = "test crates/damper-macos/src/lib.rs::the_mac_system_passes_the_system_contract"

[[claim]]
id = "c13"
text = "A permit the command admits for a process is freed when that process is killed"
check = "test crates/damper-cli/tests/cli.rs::a_permit_bound_to_a_process_is_freed_when_the_process_is_killed"

[[claim]]
id = "c14"
text = "A refusal prints its reason on standard output and exits with 3"
check = "test crates/damper-cli/tests/cli.rs::a_refusal_prints_its_reason_on_standard_output_and_exits_3"

[[claim]]
id = "c15"
text = "The schema lists every output and error code, and matches its snapshot"
check = "test crates/damper-cli/tests/cli.rs::the_schema_lists_every_output_and_error_code_and_matches_its_snapshot"

[[claim]]
id = "c16"
text = "Two products share one budget through the libraries alone, and speculation gives way"
check = "test crates/damper-consumer/tests/consumer.rs::two_products_share_one_budget_and_speculation_gives_way"

[[claim]]
id = "c17"
text = "Each crate depends only on the crates it is allowed, and the core on nothing"
check = "test crates/damper-cli/tests/architecture.rs::every_damper_crate_depends_only_on_its_allowed_crates"

[[claim]]
id = "c18"
text = "A decision with eight permits held takes at most 1 ms at the median on this Mac"
check = "command ledgerbook summary --measurement damper-admit --batch last --observation admit_us --require-completed --require-median-at-most admit_us=1000"

[[claim]]
id = "c19"
text = "An unrelated process adds its own measured excess until its identity changes"
check = "test crates/damper/tests/rules.rs::an_unrelated_process_adds_its_own_excess_until_its_identity_changes"

[[claim]]
id = "c20"
text = "A waiting caller retries after pressure falls and a permit is released without holding the ledger transaction"
check = "test crates/damper/tests/rules.rs::waiting_rechecks_pressure_and_released_permits_outside_the_transaction"

[[claim]]
id = "c21"
text = "A deadline returns the most recent refusal without a late reservation and a permanently oversized request never waits"
check = "test crates/damper/tests/rules.rs::expiry_returns_the_last_refusal_and_never_reserves_after_the_deadline"

[[claim]]
id = "c22"
text = "An existing write path selects a disk volume. Aliases share reservations and other devices still share the memory budget."
check = "test crates/damper/tests/rules.rs::disk_follows_the_device_while_memory_remains_machine_wide"

[[claim]]
id = "c23"
text = "A stored permit retains its device ID. Legacy records without an ID still load and malformed IDs are refused."
check = "test crates/damper-fs/src/ledger.rs::a_record_reads_back_as_it_was_written"
+++
# damper: one machine-wide budget of memory and disk, with permits shared across processes

## Context

On one machine, many programs start work that takes memory and disk: a model server, copy-on-write forks of a session, indexers, builds. Each guards itself, if at all, and none knows of the others. When their sum passes what the machine has, the system compresses, swaps and finally kills, and the work lost is whatever the kernel picked, not the work that mattered least.

Something must decide, before each unit of work starts, whether it fits one budget shared by every program, with real work before speculative work, and say what to drop first when it does not.

**The field, checked on 2026-12-16 from documentation, issues and papers (nothing was run):**

- **Operating-system mechanisms** give signals and limits, and decide no admission. Linux cgroups v2 enforce limits, and PSI reports pressure; both are Linux only. macOS has no cgroups; it reports a memory-pressure level (`kern.memorystatus_vm_pressure_level`: 1, 2 or 4) and a per-process `phys_footprint`, and Apple advises the level over free memory, because the compressor makes free memory misleading. systemd-oomd kills after the fact.
- **Schedulers** (Kubernetes requests, priority and eviction; Nomad; Slurm; Ray's memory monitor) hold the model to copy: priority classes, the lowest evicted first, a reserve kept free. They are cluster systems. Bazel's `--local_resources` is a static pool with estimates far off; the make jobserver counts tokens, not bytes, and loses them when a holder is killed; GNU parallel's `--memfree` is the do-it-yourself design done well, as a command and on free memory alone.
- **Rust crates:** `memory-admission` is the closest, a byte-weighted gate in one process with no priority, no disk and no macOS pressure level, and it lets work through when memory cannot be read. `memory-budget` leases bytes in one process. Weighted semaphores are sound building blocks with no system signal.
- **Model servers and sandboxes** (vLLM, llama.cpp, Ollama, LM Studio, cloud sandboxes) guard their own memory only, with estimates often two to four times off.

No alternative found holds one budget across programs, with priority, pressure and disk, and frees what a dead process held. The advantage damper is built for is that one: **one budget across every program on the machine**, which says what to drop first. It is measured by its tests and by the cost of a decision, not against an alternative, since none does the same job.

**This Mac, 2026-12-16:** 24 GiB of memory (`hw.memsize`), pressure level 1, 16 KiB pages. On the data volume, `statfs` gave `f_bavail × f_bsize` = 570,985,975,808 bytes, the same as `NSURLVolumeAvailableCapacityKey` and the container's free space in `diskutil`. `NSURLVolumeAvailableCapacityForImportantUsageKey`, which counts space the system may purge, gave 573,205,942,848: 2.2 GB (0.4%) more.

## Current State

### What it is

damper is a library with a small command. A program asks before each unit of work and gets a permit or a refusal; damper runs nothing. It ships a command, and is not a library alone, because its consumers are separate processes that share a ledger kept on the machine, which a person must be able to see and clear.

### The request and the answer

- **A request** carries its consumer's name, its class (`real` or `speculative`), the cost of each unit in bytes of memory and disk, how many units, and what the consumer reports using now. Its cost is the units' cost; what it uses now replaces its permits in the total when it is larger, so a measured use corrects an estimate that was too low.
- **The answer** is a permit with an id, or a refusal with a constant reason and the permits to drop first. The six reasons, in the order they are checked: `too_large` (larger than the whole budget), `memory_pressure` (critical for any work, warn for speculative work), `disk_space` (the free disk would fall below the disk reserve), `memory_budget`, `disk_budget`, and `reserve` (speculation would take what is kept for real work). The permits to drop are the fewest of a lower class that make room, newest first, so speculation goes before real work and never displaces anything; under critical pressure, every speculative permit.
- **Errors** are the cases of one enum, each with a constant code, and say nothing of a command line.

### The budget and its defaults

Four settings, each a size or a percentage, from a flag, then `DAMPER_<SETTING>`, then `~/.chrysopoet/damper/config.toml`, then the default:

| Setting | Default | Why |
|---|---|---|
| `memory` | 50% of physical memory | 12 GiB on the 24 GiB reference Mac: the budget its local work needs, with half left for the system, the user's applications and every program that does not ask |
| `memory_reserve` | 25% of the memory budget | Real work always finds a quarter that speculation cannot take |
| `disk` | 10% of the free disk | Copy-on-write forks grow as they write; a tenth keeps nine tenths of the free space for everything else. Read at each decision, so it shrinks as the disk fills |
| `disk_reserve` | 25% of the disk budget | As for memory, and the free disk that no permit may take |

The budget is resolved against the machine at each decision. A budget of 0, or a reserve larger than its budget, is an error, not a budget that admits nothing.

### The ledger and how a permit is freed

The ledger is a folder of files, `~/.chrysopoet/damper/ledger/`: a lock taken for the length of one decision, and one JSON record per permit, written to a temporary file and renamed. Every process that asks reads and changes it under that lock, so decisions are made one at a time across the machine, and no daemon runs. A permit has one of two holders:

- **A lock,** for a program that holds its permit itself: a file beside the record, locked by the holder for as long as the permit lives. The system releases the lock when the holder ends, however it ends. The permit is released explicitly, or when it is dropped.
- **A process and its start time,** for a permit asked for on another process's behalf, as the command does for its caller: the permit lives while a process with that id and that start time runs, so a reused id does not keep it.

Each decision first removes the permits whose holder is gone. A holder that cannot be looked up keeps its permit, since an unknown holder is not a dead one, and a machine that cannot be read is an error, never a guess.

For admission and preview, group the remaining permits by process ID. Charge the larger of their total memory reservation and the largest available footprint for that process. A missing reading leaves reservations intact. When a process holds permits for the requesting consumer, its excess counts toward that consumer’s current report to avoid charging it twice. Other processes keep their full charge. Recompute after each proposed release. Disk and the stored permit costs stay unchanged.

### Waiting for room

`admit_until` attempts admission immediately. On a temporary refusal it drops the transaction, waits for a signal or a retry interval and makes a fresh decision before the monotonic deadline. It returns the last refusal at expiry. A request larger than the entire budget returns immediately. Errors propagate. The deadline bounds retries. It cannot interrupt an in-progress ledger operation. The macOS waiter listens for normal and warning memory pressure and rechecks at most every 25 ms while waiting, including for releases by other processes. No queue order is guaranteed.

### Disk by volume

A request can name an existing write path. Without a path, the command uses the home directory. Read free space and the device ID from one open descriptor. Store only the ID with the permit. Apply disk budgets, reserves and current disk reports to that volume. Paths on the same device share a total. A record without a volume counts on every device until released. All memory remains machine-wide. A missing path is an error. Listing shows all live permits with disk totaled for the selected volume.

### Reading the machine

The macOS adapter reads physical memory (`hw.memsize`), the pressure level, each holder's `phys_footprint` (`proc_pid_rusage`), a process's start time (`proc_pidinfo`) and the free disk with `fstatfs`, `f_bavail × f_bsize`. Purgeable space is not counted: it is freed when the system decides, not when damper admits, and it was 0.4% of the free space when measured. Windows reports UnsupportedSystem.

Linux uses procfs, PSI and a unified cgroup v2 mount at /sys/fs/cgroup. Cap physical memory by the least visible memory.max and use the worst pressure of the machine and visible ancestors. Read free bytes with fstatvfs on the selected open descriptor. Bind a PID to boot time plus start ticks. RSS is an approximate resident count that includes shared pages. Use a single PID and cgroup namespace per ledger. Hidden ancestors, clock adjustments and tick resolution limit identity and budget accuracy.

Use the ten-second pressure averages. Warn at some >= 10%, and give critical precedence at full >= 25%. In ARM Linux 6.18.60 Ledgerbook batches 20261227T091800-bfa9 and 20261227T091850-1bf1 a 48 MiB tmpfs write gave 0% without throttling, 14.95–16.14% with a 16 MiB high limit and active peer, and 28.99–32.61% throttled alone. Both counters moved together. The cutoffs separate these fixtures only. There was no OOM event. Missing pressure data refuses the reading.

### Offline device placement

Compare equal, single and weighted placements of homogeneous units on independent pools using Proportion limits. For weighted placement find the earliest feasible deadline by binary search. Each calibrated device completes at most its local limit or the deadline divided by compute plus transfer time per unit, whichever is smaller. Break ties in input order. If calibrated capacity falls short, try one fitting device without a duration claim. A lost device has zero capacity. Quiesce prior assignments before repartitioning unfinished ranges. This comparison cannot admit live work. Keep the existing scheduler pending a hardware trial.

### Offline power comparisons

Compare paired executions with matching task IDs, foreground roles and power conditions. Bound each unknown interval by zero and a common independently justified power ceiling. Credit an improvement only when the worst candidate efficiency exceeds the best baseline efficiency, every verified result is preserved, and neither elapsed time nor any foreground latency increases. Missing condition information cannot support a change. This comparison makes no live admission decision.

### Interface and crates

- **Library:** `Damper::new(ledger, system, budget)`, with `admit`, `admit_for` (on another process's behalf), `release`, `list` and `clear`. The ports are `Ledger` (with `Session` and `Hold`) and `System`.
- **Command:** `damper list`, `admit` (bound to `--pid`, by default its caller), `release ID`, `clear` (the word `permits` typed, or `--yes`) and `schema`, each with `--json`. A refusal is printed on standard output and exits with **3**, damper's one product-specific exit code, so a script tells "refused by the budget" from a failure (1) and a wrong request (2).
- **Crates:** `damper` (the core, no dependencies), `damper-fs` (the ledger, damper's place and the settings), `damper-macos` and `damper-linux` (native readings), `damper-testkit` (fakes and contract tests), `damper-consumer` (tests only, through the libraries) and `damper-cli` (the command, which nothing depends on).

### Stage, publishing, and other products

No stage is recorded yet; the owner records it. Publishing needs the criteria every product meets: the systems supported, an interface that has stopped changing, and a repository checked for secrets and internal paths. Another product uses damper through a path dependency while both are developed side by side, and through a git tag once damper is stable.

### Tests

The core rules, the contracts and the command run in the CI group, and on macOS in every local group; the tests that read the machine run where it can be read. The cost of a decision is a ledgerbook measurement, run by hand in the local 30-minute group.

## Consequences

- Every program on the machine that asks shares one budget, and a crash frees what it held without anyone cleaning up.
- A program that does not ask is not counted. damper admits; it enforces nothing, and the pressure level is what catches the rest.
- A decision costs a lock, a folder read and a few system calls. It must stay far below the cost of starting a unit of work, which a claim bounds.
- Consumer reports and holder footprints correct low estimates. Several consumers can share one process, so the system can measure their combined footprint without distinguishing individual shares.
- The caller must select an existing location on the intended device. Different volumes can still share backing storage, so every decision also checks current free space.
- Windows can release and clear permits. Admission requires macOS or Linux with readable PSI and cgroup v2.

## Alternatives considered

- **A process id alone as the holder.** Ids are reused, and checking one needs the machine adapter even to release. Rejected for a holder that is a program; kept, with the start time, for the command's caller.
- **A lock alone as the holder.** The command exits right after it answers, so it cannot hold a lock for its caller. Rejected as the only holder.
- **A daemon that owns the budget.** One more process to start, keep alive and secure, and its crash loses every permit. A locked folder gives the same one-at-a-time decisions with nothing running.
- **Tokens, as the make jobserver does.** Tokens count work, not bytes, and a killed holder loses them.
- **Adopting `memory-admission`.** One process, with no priority, no disk and no pressure level, and it admits when memory cannot be read.
- **Kernel enforcement with cgroups.** The Linux adapter reads limits and pressure. It never writes limits or moves processes.
- **Free memory instead of the pressure level.** On macOS the compressor makes free memory misleading, as Apple's guidance says.
- **Counting purgeable space as free.** It is freed when the system decides, not when work starts; counting it would admit writes the disk cannot take yet.
- **Letting work through when the machine cannot be read.** A silent wrong answer; damper fails with `system_unreadable` instead.
- **A library alone, without a command.** The ledger is data on the machine that a person must be able to see and clear.
