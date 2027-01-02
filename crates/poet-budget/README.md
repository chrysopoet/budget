# poet-budget

The core of `poet-budget`: requests, the budget specification, the rule that admits or refuses, and `Budget`, which makes every decision. It holds no I/O and depends on nothing, and on no adapter ([machine-budget ADR](../../docs/adr/machine-budget.md)).

## Use

Use `power::compare` to replay two executions of the same workload
under one power condition. Include queueing in foreground times and
preserve unsuccessful task IDs. Give each interval its cumulative end
time and mean milliwatts. Represent gaps explicitly with `None` and
provide an independently justified power ceiling for both executions.
The last interval must end at the trace duration.

`Summary::tasks_per_joule` returns the efficiency bounds. The upper
bound can be unknown. An improvement requires a strict gain even at
the least favorable bounds, no lost verification, no slower foreground
request and no increase in total elapsed time. Unknown host conditions
cannot support an improvement. The [synthetic controls](../poet-budget-consumer/tests/power.rs)
exercise the comparison only. Live admission is unchanged.

Use `device::plan` for offline comparisons on independent memory pools.
Supply per-device unit limits, transfer times and matching compute times.
Set a lost device's limit to zero. Quiesce old work and retry only unfinished
ranges. The [fixture](../poet-budget-consumer/tests/devices.txt) holds a pinned
synthetic capacity table. Its rates are synthetic. A plan grants no permit.

At the estimator boundary map allocated bytes to `units::Reservation`, measured
residency to `units::Resident` and the machine limit to `units::Capacity`.
Use an explicit byte, GB or GiB suffix. Each PID pays the larger of its summed
reservations and measured footprint. Unknown residency leaves the reservation
in force. Use `Duration` for elapsed time and add it to a monotonic `Instant`
with `checked_add` for a deadline.

For planned work, validate the footprint in the host and call `Budget::dispatch`
at execution time. Only `Dispatch::Ready` permits work. Hold its permit through
completion, including any cancellation cleanup. A wait reserves nothing. The
host sets a deadline and retries after a change. A refusal requires replanning.

Use `replay::schedule` for offline FIFO comparisons. Each operation holds its
peak for its full duration, including idle time. Count a set of shared pages once
only when its identity and size are established. Include uncertain pages in each
operation's private cost. Replay never grants a permit.

`replay::Cycle` compares unloading, a timed warm reserve and full retention.
In the synthetic consumer test, unloading meets the deadline when the compiler
cannot fit beside the model. Keeping it warm avoids a reload when both fit.
These cases assume instantaneous releases and supplied headroom at transitions.
Check actual releases and ask for admission again before starting work.

The crate documentation's Quick start, which is the main README's, runs as a doc test. In short:

```rust
let budget = Budget::new(place.ledger(), system, spec);           // the adapters the caller takes
let request = Request::new(Consumer::parse("indexer")?, Class::Real, Cost::new(512 << 20, 0))
    .units(4)                                                       // the next 4 units
    .now(Cost::new(used_memory, 0));                                // what it uses already
match budget.admit(&request)? {
    Admission::Admitted(permit) => { /* work; drop the permit or call permit.release() */ }
    Admission::Refused(refusal) => { /* refusal.reason, and refusal.to_drop to release first */ }
}
```

Use `request.writing_under(path)` to select the volume of an existing path and `list_at(Some(path))` to see its reserved totals. Set `Reading.volume` to a device ID in adapters that support paths. Ledger adapters must copy `NewPermit.volume` to `Record.volume`. Use `None` for unscoped records whose disk counts on every volume until release.

| `Budget` call | Does |
|---|---|
| `admit_until(request, deadline, wait)` | Try immediately, then retry temporary refusals before a monotonic deadline. Returns the last refusal at expiry. On macOS use `poet_budget_macos::MacWait::new()` for pressure notifications and periodic checks for released permits. |
| `admit(request)` | A `Permit` held by this process, or a `Refusal`. The permit is freed by `release()`, by `Drop`, or when the process ends |
| `admit_for(request, pid)` | The same for another running process, as a `Record`; freed by `release(id)` or when that process ends. `NoSuchProcess` when it is not running |
| `release(id)` | Frees one permit, whoever holds it |
| `list()` | The budget, machine reading, reserved totals and each permit's holder footprint. Use `preview()` for admission cost including excess memory once per process. |
| `clear()` | Removes every permit, including one that cannot be read; how many there were |

| Port | Is for | Adapters |
|---|---|---|
| `Ledger`, with `Session` and `Hold` | The permits, shared by every process, changed one decision at a time | `FileLedger` in [`poet-budget-fs`](../poet-budget-fs/README.md), `MemoryLedger` in [`poet-budget-testkit`](../poet-budget-testkit/README.md) |
| `System` | Physical memory, memory pressure, free disk, and whether a process runs, with its start time and footprint | `MacSystem` in [`poet-budget-macos`](../poet-budget-macos/README.md), `FakeSystem`, and `NoSystem` here for callers that only release |

## Rules

- **A request** names its consumer (1 to 64 of `A-Z a-z 0-9 . _ -`), its class (`real` or `speculative`), the cost of each unit, how many units (at least 1), and what it uses now. Its cost is the units' cost, or what it uses now when that is larger than its permits. A request of 0 units, or one whose cost overflows, is `InvalidRequest`.
- **The budget** has four settings, each a size or a percentage: `memory` (of physical memory, default 50%), `memory_reserve` (of the memory budget, 25%), `disk` (of the free disk, 10%) and `disk_reserve` (of the disk budget, 25%). A budget of 0, or a reserve above its budget, is `InvalidBudget`.
- **The rule**, in order, gives the first reason that applies:

  | Reason code | When | `to_drop` |
  |---|---|---|
  | `too_large` | The request alone is larger than the whole budget | empty |
  | `memory_pressure` | Pressure is critical, or warn for speculative work | under critical, every speculative permit, newest first |
  | `disk_space` | The free disk would fall below the disk reserve | empty |
  | `memory_budget`, `disk_budget` | The permits and the request exceed the budget (speculation's limit is the budget less its reserve) | the fewest lower-class permits that make room, newest first |
  | `reserve` | Speculative work would take the reserve | empty |

- **A permit is live** while its holder is: a lock the holder keeps open, or a process with the same start time. A permit whose holder is gone is removed at the next decision; when the machine cannot be read, it is kept.
- **Errors** are the cases of `Error`. They say what happened and nothing about a command line.

## Test

`tests/rules.rs` checks every rule with the in-memory ledger and the fake machine.
