# damper-cli

The `damper` command. It parses arguments, calls [`damper`](../damper/README.md) with the adapters of [`damper-fs`](../damper-fs/README.md) and [`damper-macos`](../damper-macos/README.md), and prints the answer. Nothing depends on it, and it holds no rule of its own ([ADR xnuu](../../docs/adr/2026-12-16-002606-xnuu-damper-one-machine-wide-budget-of-memory-and-disk-with-permi.md)).

`damper --help` lists the commands and their flags, and `damper schema` prints the config file's form, every `--json` output and every error code; neither is copied here.

Use `--write-path DIR` with `admit`, `admit --preview` or `list` to select an existing location for disk accounting. The default is the home volume. The list includes every permit and totals disk only for the selected volume. Memory is shared across volumes.

| Command | Does |
|---|---|
| `list` | The budget, the machine and every permit, with each holder's footprint |
| `admit` | Asks for a permit bound to a process (`--pid`, by default the caller's shell), freed when that process ends |
| `release ID` | Frees one permit |
| `clear` | Removes every permit, after the word `permits` is typed, or with `--yes` |
| `schema` | The JSON Schema document |

- **Settings:** `list` and `admit` take `--memory`, `--memory-reserve`, `--disk` and `--disk-reserve`, which win over `DAMPER_<SETTING>`, then `~/.chrysopoet/damper/config.toml`, then the default.
- **Exit codes:** 0 done; 1 a failure outside the request (`unsupported_system`, `ledger_busy`, `ledger_corrupt`, `system_unreadable`, `no_home`, `unusable`, `prompt`); 2 a wrong or refused request (`usage`, `invalid_request`, `invalid_budget`, `no_such_permit`, `no_such_process`, `no_terminal`, `not_confirmed`); **3 refused by the budget**, with the refusal on standard output; 130 interrupted; 141 output closed.
- [Linux](../damper-linux/README.md) requires PSI and unified cgroup v2. Windows reports `unsupported_system` for `list` and `admit`. `release` and `clear` read only the ledger and work everywhere.

## Test

`tests/cli.rs` runs the real binary in a scratch home: each command's exit code, output and `--json` shape against the schema, a refusal, a permit freed when its process is killed, the prompt, usage errors as JSON, the schema against the config parser, and the schema's snapshot (`UPDATE_SNAPSHOTS=1` rewrites it). `tests/architecture.rs` checks the dependencies between the crates, and `tests/documentation.rs` the READMEs. `measurements/admission/admit_cost.rs`, run by `measurements/admission/admit-cost.toml` with ledgerbook, measures what a decision costs.
