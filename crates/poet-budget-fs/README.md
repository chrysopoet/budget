# poet-budget-fs

The file adapters of `poet-budget`: the ledger of permits as a folder of files, `poet-budget`'s place in the home directory, and the budget settings from the config file and the environment. It depends on [`poet-budget`](../poet-budget/README.md) only, with `serde_json` and `toml` ([machine-budget ADR](../../docs/adr/machine-budget.md)).

## Use

```rust
let place = poet_budget_fs::Place::here()?;                  // ~/.chrysopoet/budget/
let spec = poet_budget_fs::read_budget(&place, &[])?;        // default, config.toml, POET_BUDGET_*
let budget = poet_budget::Budget::new(place.ledger(), system, spec);
```

| Item | Does |
|---|---|
| `Place::here()`, `Place::for_home(home)` | `poet-budget`'s folder: `~/.chrysopoet/budget/`, or under another home |
| `Place::home()`, `Place::root()`, `Place::ledger()`, `Place::config()` | The home directory, the data folder, the ledger in `ledger/`, and the path of `config.toml` |
| `FileLedger::at(dir)` | A ledger in any folder; every process that opens the same folder shares it |
| `read_budget(place, overrides)` | The budget: the default, then `config.toml`, then `POET_BUDGET_MEMORY`, `POET_BUDGET_MEMORY_RESERVE`, `POET_BUDGET_DISK`, `POET_BUDGET_DISK_RESERVE`, then the overrides. A later source wins |
| `read_budget_with(place, overrides, env)` | The same, with the environment read through `env` |

## Formats

- **The ledger folder** holds `lock`, locked for the length of one decision (a wait of up to 5 s, then `LedgerBusy`), and `permits/`, with one `<id>.json` per permit. A permit held by an open lock has `<id>.lock` beside it, locked by its holder for as long as the permit lives; the system releases that lock when the holder ends, however it ends. A record is written to a temporary file and renamed, so a reader never sees half of one. A record that cannot be read is `LedgerCorrupt`, and `clear` removes it.
- **`config.toml`** holds any of `memory`, `memory_reserve`, `disk` and `disk_reserve`, each a string such as `"12GiB"` or `"50%"`, or a number of bytes. Another key is refused, so a typing error is never ignored. `poet-budget schema` prints its JSON Schema.
- **An error names its source:** the config file's path, the variable or the override.

## Test

`tests/fs.rs` runs the ledger contract on real folders, admits from 16 threads at once against one budget, frees the permit of a process that is killed, removes a record that cannot be read, and checks the order of the settings.
