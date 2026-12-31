# poet-budget-consumer

A stand-in for a product that asks `poet-budget` before its work. It has no code: its tests are the code. They use the library crates [`poet-budget`](../poet-budget/README.md), [`poet-budget-fs`](../poet-budget-fs/README.md), [`poet-budget-macos`](../poet-budget-macos/README.md) and [`poet-budget-testkit`](../poet-budget-testkit/README.md) only, never the command, so anything that only the command knows shows up as a test that cannot be written.

## What the tests do

1. Two products share one budget through one ledger folder. Speculative permits stop at the reserve; real work that does not fit is refused with `memory_budget` and the newest speculative permit to drop; once it is dropped, the real work is admitted; under memory pressure, speculation is refused.
2. A product reads the real machine on macOS, holds a permit and sees its own footprint; on another system it gets `UnsupportedSystem`.

It is also the shortest example of how a product uses `poet-budget`: read `tests/consumer.rs`.
