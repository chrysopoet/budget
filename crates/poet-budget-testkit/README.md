# poet-budget-testkit

Fakes of `poet-budget`'s ports and the contract tests every adapter passes. It depends on [`poet-budget`](../poet-budget/README.md) only. Tests use it; a program does not ship it.

| Item | Is |
|---|---|
| `MemoryLedger` | A ledger in memory. `fail_with(error)` makes the next sessions fail; `crash(id)` frees a permit's hold as if its process had died |
| `FakeSystem` | A machine the test sets: 16 GiB, normal pressure, 100 GiB free, the current process running. `set_reading`, `set_pressure`, `start_process`, `end_process`, `fail_with`. Its clones share one machine |
| `ledger_contract(make)` | What every `Ledger` must do: records read back with unique ids and a rising sequence, a lock held while its hold lives, release, removal, and `clear` of every kind of permit |
| `system_contract(system)` | What every `System` must do: a reading with memory, the current process found with a start time, an unused pid not found |

`tests/contract.rs` runs both contracts against the fakes; [`poet-budget-fs`](../poet-budget-fs/README.md) and [`poet-budget-macos`](../poet-budget-macos/README.md) run them against the real adapters.
