+++
id = "chrysopoet/budget/machine-budget"
area = "product"

[[claim]]
id = "c1"
text = "Real work may use the reserve and speculative work never does"
check = "test crates/poet-budget/tests/rules.rs::real_work_gets_the_reserve_and_speculation_never_does"

[[claim]]
id = "c2"
text = "Under warn pressure speculative work is refused, and under critical pressure all work is, naming every speculative permit to drop"
check = "test crates/poet-budget/tests/rules.rs::memory_pressure_refuses_speculation_under_warn_and_everything_under_critical"

[[claim]]
id = "c3"
text = "A refusal names the fewest permits of a lower class to drop, newest first"
check = "test crates/poet-budget/tests/rules.rs::the_fewest_lower_class_permits_are_named_newest_first"

[[claim]]
id = "c4"
text = "What a consumer reports using replaces its permits in the total when it is larger"
check = "test crates/poet-budget/tests/rules.rs::what_a_consumer_reports_using_replaces_its_permits_when_larger"

[[claim]]
id = "c5"
text = "A permit bound to a process is freed when the process ends or its id is reused"
check = "test crates/poet-budget/tests/rules.rs::a_permit_bound_to_a_process_is_freed_when_the_process_ends_or_its_id_is_reused"

[[claim]]
id = "c6"
text = "A permit is freed by release, by drop, by its holder ending and by clear"
check = "test crates/poet-budget/tests/rules.rs::a_permit_is_freed_by_release_by_drop_by_its_holder_ending_and_by_clear"

[[claim]]
id = "c7"
text = "A ledger or machine that fails is an error, and nothing is admitted"
check = "test crates/poet-budget/tests/rules.rs::a_failing_ledger_or_machine_is_an_error_and_nothing_is_admitted"

[[claim]]
id = "c8"
text = "The file ledger passes the same ledger contract as the fake"
check = "test crates/poet-budget-fs/tests/fs.rs::the_file_ledger_passes_the_ledger_contract"

[[claim]]
id = "c9"
text = "Concurrent requests from many threads never admit more than the budget"
check = "test crates/poet-budget-fs/tests/fs.rs::concurrent_requests_never_admit_more_than_the_budget"

[[claim]]
id = "c10"
text = "A permit held by a lock is freed when its process is killed"
check = "test crates/poet-budget-fs/tests/fs.rs::a_permit_is_freed_when_its_process_is_killed"

[[claim]]
id = "c11"
text = "A setting comes from a flag, then the environment, then the config file, then the default"
check = "test crates/poet-budget-fs/tests/fs.rs::a_flag_wins_over_the_environment_which_wins_over_the_config_file_which_wins_over_the_default"

[[claim]]
id = "c12"
text = "The macOS adapter passes the system contract on this Mac"
check = "test crates/poet-budget-macos/src/lib.rs::the_mac_system_passes_the_system_contract"

[[claim]]
id = "c13"
text = "A permit the command admits for a process is freed when that process is killed"
check = "test crates/poet-budget-cli/tests/cli.rs::a_permit_bound_to_a_process_is_freed_when_the_process_is_killed"

[[claim]]
id = "c14"
text = "A refusal prints its reason on standard output and exits with 3"
check = "test crates/poet-budget-cli/tests/cli.rs::a_refusal_prints_its_reason_on_standard_output_and_exits_3"

[[claim]]
id = "c15"
text = "The schema lists every output and error code, and matches its snapshot"
check = "test crates/poet-budget-cli/tests/cli.rs::the_schema_lists_every_output_and_error_code_and_matches_its_snapshot"

[[claim]]
id = "c16"
text = "Two products share one budget through the libraries alone, and speculation gives way"
check = "test crates/poet-budget-consumer/tests/consumer.rs::two_products_share_one_budget_and_speculation_gives_way"

[[claim]]
id = "c17"
text = "Each crate depends only on the crates it is allowed, and the core on nothing"
check = "test crates/poet-budget-cli/tests/architecture.rs::every_poet_budget_crate_depends_only_on_its_allowed_crates"

[[claim]]
id = "c18"
text = "A decision with eight permits held takes at most 1 ms at the median on this Mac"
check = "command cargo run -q --manifest-path ../../eval/src/Cargo.toml --bin poet-eval -- summary --db \"$HOME/.chrysopoet/workspaces/chrysopoet/poet-eval/poet-eval.db\" --measurement damper-admit --batch last --observation admit_us --require-completed --require-median-at-most admit_us=1000"

[[claim]]
id = "c19"
text = "An unrelated process adds its own measured excess until its identity changes"
check = "test crates/poet-budget/tests/rules.rs::an_unrelated_process_adds_its_own_excess_until_its_identity_changes"

[[claim]]
id = "c20"
text = "A waiting caller retries after pressure falls and a permit is released without holding the ledger transaction"
check = "test crates/poet-budget/tests/rules.rs::waiting_rechecks_pressure_and_released_permits_outside_the_transaction"

[[claim]]
id = "c21"
text = "A deadline returns the most recent refusal without a late reservation and a permanently oversized request never waits"
check = "test crates/poet-budget/tests/rules.rs::expiry_returns_the_last_refusal_and_never_reserves_after_the_deadline"

[[claim]]
id = "c22"
text = "An existing write path selects a disk volume. Aliases share reservations and other devices still share the memory budget."
check = "test crates/poet-budget/tests/rules.rs::disk_follows_the_device_while_memory_remains_machine_wide"

[[claim]]
id = "c23"
text = "A stored permit retains its device ID or null when unscoped; records missing the volume key or with malformed IDs are refused."
check = "test crates/poet-budget-fs/src/ledger.rs::a_record_reads_back_as_it_was_written"

[[claim]]
id = "c24"
text = "Offline device shares account for transfer costs and respect local capacity."
check = "test crates/poet-budget-consumer/tests/devices.rs::weight_by_compute_and_transfer_and_respect_each_bound"

[[claim]]
id = "c25"
text = "A device loss or missing calibration preserves the uncommitted range or refuses it."
check = "test crates/poet-budget-consumer/tests/devices.rs::loss_and_missing_rates_preserve_only_the_remaining_work"

[[claim]]
id = "c26"
text = "Bounded weighted splits match exhaustive placement on small synthetic devices."
check = "test crates/poet-budget-consumer/tests/devices.rs::weighted_partition_matches_exhaustive_placement"

[[claim]]
id = "c27"
text = "Boundary cases show that excess usage prevents over-admission and a smaller reading never reduces the reservation."
check = "test crates/poet-budget/tests/rules.rs::each_live_holder_costs_at_least_its_permits_and_at_least_its_footprint"

[[claim]]
id = "c28"
text = "Sustained thermal coexistence guard escalates on two .fair-masked degraded windows, recovers on two lingering-.fair windows, latches sticky fallback on severe/parity/unknown/critical breaches until reset, and rejects unisolated DRAM-contention recovery."
check = "test crates/poet-budget/src/thermal.rs::fair_masked_escalation_lingering_fair_recovery_sticky_fallback_and_dram_isolation"

[[claim]]
id = "c29"
text = "Short-burst CPU power guard enforces exact power::compare adverse unobserved-gap bounds, routes proven deferrable bursts to Performance pacing or continuous coalescing without foreground Nominal/Fair latency regression, restricts Super race-to-idle to strict-SLA AC escape hatches, and latches sticky fail-closed rollback on safety breaches."
check = "test crates/poet-budget/src/burst.rs::burst_policy_routes_deferrable_coalesce_strict_sla_and_sticky_rollback"
+++
# Machine-Wide Memory and Disk Admission Budget

## Current State

`poet-budget` is a library and CLI (`poet-budget status`, `inspect`, `admit`, `release`, `clear`, `schema`) that coordinates a single machine-wide memory and per-volume disk budget across independent processes without a daemon. It decides whether a unit of work may start; it never spawns or kills processes itself.

### Admission Rules and Priority Classes

- **Requests:** Specify consumer name, priority class (`real` or `speculative`), per-unit memory and disk costs, unit count, optional target write path, and current consumer usage. When a consumer's reported usage exceeds its active permits, the larger figure is charged.
- **Refusal order and eviction hints:** Refusals carry a constant reason checked in order: `too_large`, `memory_pressure` (critical refuses all work; warn refuses speculative work), `disk_space` (free disk would breach disk reserve), `memory_budget`, `disk_budget`, and `reserve` (speculation cannot consume the reserve kept for real work). Refusals name the fewest lower-class permits to drop (newest first), or all speculative permits under critical pressure.
- **Defaults and precedence:** Flags override `POET_BUDGET_<SETTING>`, which overrides `~/.chrysopoet/budget/config.toml`, which overrides defaults (`memory = 50%` of physical memory, `memory_reserve = 25%` of memory budget, `disk = 10%` of free volume space, `disk_reserve = 25%` of disk budget). Zero budgets or reserves exceeding their budget are errors.

### Daemonless File Ledger and Holder Accounting

- **Ledger:** `~/.chrysopoet/budget/ledger/` holds a transaction lock acquired per decision and one atomically renamed JSON record per permit.
- **Holders:** Library callers hold an open OS lock file released automatically on drop, explicit release, or process exit/crash. CLI callers bind permits to `(pid, start_time)` so exited processes are reclaimed and reused PIDs cannot inherit stale permits. Unknown holder states are preserved and unreadable machine readings fail closed with `system_unreadable`.
- **Actual footprint accounting:** Active permits are grouped by PID; each live holder is charged `max(reserved_permits, observed_footprint)` so low estimates cannot cause over-admission and low readings never shrink reservations. Excess for a process owned by the requesting consumer counts against its current report to avoid double-charging; unrelated processes contribute their excess until process identity changes.

### Waiting, Disk Volumes, and Platform Adapters

- **Bounded waiting (`admit_until`):** Drops the ledger transaction between retries, waits on pressure signals or a retry interval (at most 25 ms on macOS), and returns the latest refusal at deadline expiry without reserving late. Permanently oversized requests fail immediately.
- **Per-volume disk accounting:** An existing write path (defaulting to the home directory) selects a volume via a single open descriptor's free space and device ID. Paths on the same device share disk reservations; unscoped records (`volume: null`) count on every volume. Memory stays machine-wide.
- **macOS (`poet-budget-macos`):** Reads `hw.memsize`, `kern.memorystatus_vm_pressure_level`, `proc_pid_rusage` (`phys_footprint`), `proc_pidinfo` start times, and `fstatfs` non-purgeable free bytes (`f_bavail * f_bsize`).
- **Linux (`poet-budget-linux`):** Reads procfs, PSI ten-second averages (warn at `some >= 10%`, critical at `full >= 25%`), unified cgroup v2 `memory.max` and ancestor pressure, `fstatvfs` free space, and boot-time + start-tick PID identity; reports approximate RSS. Missing pressure readings fail closed.
- **Windows:** Reports `UnsupportedSystem` for live admission while supporting ledger-only `release` and `clear`.

### Offline Placement and Power Comparisons

- **Device placement:** Compares equal, single, and binary-searched weighted partitions of homogeneous units across independent calibrated pools, respecting local capacity and transfer cost, quiescing prior assignments before repartitioning unfinished work on device loss.
- **Power comparisons:** Evaluates paired traces with matching task IDs, foreground roles, and power conditions, bounding unobserved intervals between zero and an independently justified ceiling; credits changes only when worst-case candidate efficiency beats best-case baseline without regressing correctness, elapsed time, or foreground latency. Neither offline comparison performs live admission.
- **Sustained thermal coexistence (`thermal`):** Pure caller-driven state machine (`ThermalCoexistenceGuard`) coupling 2-window `.fair`-masked escalation, 2-window lingering-`.fair` recovery, fail-closed sticky fallback (severe retention drop, `Critical`/`Unknown` OS state, parity breach, invalid telemetry) with explicit `reset()`, and DRAM-contention isolation directly to `WavePolicy` and `WaveGate`.
- **Short-burst CPU power routing (`burst`):** Pure zero-dependency `BurstPowerGuard` and exact closed-form `max_safe_unobserved_gap_ppm` bound aligned with `power::compare` adverse gap semantics: routes proven deferrable bursts to Performance-cluster pacing or continuous coalescing without regressing Nominal/Fair foreground latency, restricts Super-core race-to-idle to strict-SLA plugged-in escape hatches when thermal and GPU retention remain healthy, and latches fail-closed rollback until `reset()`.

### Crates and Interface

- `poet-budget` (zero-dependency core: `Budget`, `BudgetSpec`, `ResolvedBudget`, `Ledger`, `Session`, `Hold`, `System`), `poet-budget-fs`, `poet-budget-macos`, `poet-budget-linux`, `poet-budget-testkit`, `poet-budget-consumer`, and `poet-budget-cli` (exit code `3` for budget refusal, `1` for errors, `2` for invalid usage).

## Rationale & Trade-offs

- **Locked file ledger over a daemon:** Avoids daemon lifecycle, IPC security, and crash-induced permit loss while still serializing decisions across languages and processes.
- **Dual holder models:** Lock files provide kernel-guaranteed crash cleanup for long-lived library processes, while `(pid, start_time)` bindings support short-lived CLI wrappers that exit immediately after admission.
- **Pressure levels and non-purgeable free space:** On macOS, memory compression makes raw free-memory counts misleading and purgeable space is reclaimed on the OS's schedule rather than at admission time.
- **Fail-closed on unreadable telemetry:** Admitting work when memory or pressure cannot be read risks silent over-allocation; returning an explicit error keeps safety invariants intact.
- **Advisory admission only:** `poet-budget` does not enforce cgroup limits or kill processes; uncooperative programs are reflected via OS pressure levels and footprint readings.

## Verification

- Core admission, priority, reserve, footprint excess, waiting, and per-volume rules are verified in `crates/poet-budget/tests/rules.rs`.
- Ledger contract, concurrency, lock reclamation, config precedence, and record round-trips are verified in `crates/poet-budget-fs/`.
- Platform contracts, CLI exit codes/schema snapshots, multi-consumer sharing, offline placement, and crate boundaries are verified across `crates/poet-budget-macos/`, `crates/poet-budget-cli/tests/`, and `crates/poet-budget-consumer/tests/`.
- Decision latency with eight active permits is bounded to `<= 1 ms` median via the `damper-admit` measurement claim (`c18`).
