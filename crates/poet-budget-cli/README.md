# poet-budget-cli

The `poet-budget` command. It parses arguments, calls [`poet-budget`](../poet-budget/README.md) with the adapters of [`poet-budget-fs`](../poet-budget-fs/README.md) and [`poet-budget-macos`](../poet-budget-macos/README.md), and prints the answer. Nothing depends on it, and it holds no rule of its own ([machine-budget ADR](../../docs/adr/machine-budget.md)).

`poet-budget --help` lists the commands and their flags, and `poet-budget schema` prints the config file's form, every `--json` output and every error code; neither is copied here.

Use `--write-path DIR` with `status`, `admit`, `admit --preview` or `list` to select an existing location for disk accounting. The default is the home volume. The list includes every permit and totals disk only for the selected volume. Memory is shared across volumes.

| Command | Does |
|---|---|
| `status` | Overview of machine RAM/disk headroom, configured budget and reserves, and active permits |
| `list` | The budget, the machine and every permit, with each holder's footprint |
| `inspect` | Live, ended, uncertain and unreadable permits without reclaiming them |
| `admit` | Asks for a permit bound to a process (`--pid`, by default the caller's shell), freed when that process ends |
| `release ID` | Frees one permit |
| `clear` | Removes every permit, after the word `permits` is typed, or with `--yes` |
| `schema` | The JSON Schema document |

- **Settings:** `status`, `list` and `admit` take `--memory`, `--memory-reserve`, `--disk` and `--disk-reserve`, which win over `POET_BUDGET_<SETTING>`, then `~/.chrysopoet/budget/config.toml`, then the default.
- **Exit codes:** 0 done; 1 a failure outside the request (`unsupported_system`, `ledger_busy`, `ledger_corrupt`, `system_unreadable`, `no_home`, `unusable`, `prompt`); 2 a wrong or refused request (`usage`, `invalid_request`, `invalid_budget`, `no_such_permit`, `no_such_process`, `no_terminal`, `not_confirmed`); **3 refused by the budget**, with the refusal on standard output; 130 interrupted; 141 output closed.
- [Linux](../poet-budget-linux/README.md) requires PSI and unified cgroup v2. Windows reports `unsupported_system` for `status`, `list` and `admit`. `release` and `clear` read only the ledger and work everywhere.

## Test

`tests/cli.rs` runs the real binary in a scratch home: each command's exit code, output and `--json` shape against the schema, a refusal, a permit freed when its process is killed, the prompt, usage errors as JSON, the schema against the config parser, and the schema's snapshot (`UPDATE_SNAPSHOTS=1` rewrites it). `tests/architecture.rs` checks the dependencies between the crates, and `tests/documentation.rs` the READMEs. `measurements/admission/admit_cost.rs`, run by `measurements/admission/admit-cost.toml` with `poet-eval`, measures what a decision costs.
