# Admission under different power conditions

Use the same twelve deterministic 1 MiB inputs with one and two worker
lanes on one Mac. Each task generates, compresses, expands and verifies
its input. All are submitted at the start. Task 11 is the foreground
request, last in its lane. Its response includes queueing. Allocation,
verification and cleanup inside the task count toward latency. The
one-lane and two-lane schedules are fixed. They do not change `poet-budget`
permits.

The worker reads its own `RUSAGE_INFO_V6.ri_energy_nj` at both ends of
the work interval. It rejects a missing or non-increasing counter,
an unexpected supply, non-nominal thermal state or a failed round trip.
The wrapper checks the AppleSmartBattery ExternalConnected flag
before and after the process. It fails on missing or contradictory
evidence. On this host a sandboxed pmset reported AC while the
controller and host both reported battery. Use the host for these runs.
The setup checks that an intact archive passes and corruption fails.
Check the entire batch for failures before comparing any group.

## Run

Use Apple silicon with the macOS SDK, Foundation, IOKit and zlib.
Allow one process with under 256 MiB and two minutes per batch. From
the checkout root set POWER_SOURCE to `battery` when unplugged or
`ac` on external power. Use a fresh private scratch TMPDIR. Keep
the source fixed for the full batch.

```sh
export POWER_SOURCE=battery
spec=crates/poet-budget-macos/measurements/power/jobs.toml
poet-eval spec check "$spec"
poet-eval spec run "$spec"
poet-eval summary --measurement poet-budget-power-jobs --batch last --require-completed
poet-eval compare --measurement poet-budget-power-jobs --batch last --observation efficiency --a workers-1 --b workers-2
poet-eval compare --measurement poet-budget-power-jobs --batch last --observation foreground --a workers-1 --b workers-2
poet-eval compare --measurement poet-budget-power-jobs --batch last --observation elapsed --a workers-1 --b workers-2
```

## Battery result

On one Apple silicon Mac, batch `20261227T235457-504c` completed
seven interleaved runs per group. Every run verified all 12 results.
Thermal state was nominal at both endpoints. Medians follow.

| Worker lanes | Elapsed ms | Foreground ms | Process J | Verified tasks/J |
|---|---:|---:|---:|---:|
| 1 | 161.002 | 160.998 | 1.023 | 11.735 |
| 2 | 81.625 | 81.567 | 1.054 | 11.380 |

Two lanes reduced foreground time (two-sided Mann–Whitney p=0.00058)
and reduced efficiency (p=0.002) in that first batch. Two repeats
added the independent controller check outside the timed interval.
Both repeats passed all 14 runs with nominal thermal state.

| Battery batch | Foreground ms, one / two | Tasks/J, one / two | Efficiency p |
|---|---:|---:|---:|
| 20261227T235638-27ee | 156.130 / 80.448 | 11.218 / 11.686 | 0.00058 |
| 20261227T235648-6e42 | 157.002 / 80.505 | 11.479 / 11.691 | 0.026 |

The foreground improvement repeated. The energy comparison reversed.
The wrapper, run order and machine state were not varied independently.
These within-batch tests do not establish an efficiency gain across
batches. Keep the admission rule unchanged.

## AC follow-up and whole-package replay (2026-12-31)

A paired live AC run at invariant Fair thermal state (`thermal_state = 1`,
`budget-power-policy-v1`, batch `20261231T212011-586d`, 7 interleaved runs
per lane in the workspace root) confirmed the same pattern: two lanes
halved foreground latency (`161.784 -> 80.911 ms`, `p = 5.8e-4`) while one
lane retained a 1.4% process-energy edge (`11.245` vs. `11.087 tasks/J`,
`p = 0.017`). Replaying archived Battery runs and Apple M5 Pro whole-package
`powermetrics` traces (`67_000 mW` burst ceiling) through
`poet_budget::power::compare` showed that CPU-lane battery/AC changes do not
survive conservative gap bounds, whereas only Heavy thermal whole-package
saturation justifies pacing or shifting eligible work to ANE. `Budget`'s
default memory/disk admission rule therefore remains unchanged; callers
needing paced background swarms can use `poet_budget::wave`.

## Limits

The counter covers the process. It leaves out other processes and
system-wide power costs. Endpoint checks can miss a change and return
between samples. The worker count limits parallelism without guaranteeing
simultaneous execution. A successful replay supports only this workload
under its recorded supply. A policy change needs matched machine power
traces, a justified ceiling for gaps and preservation of foreground
latency and verification under the proposed admission rule.
