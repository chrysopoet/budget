# damper-fs

The file adapters of damper: the ledger of permits as a folder of files, damper's place in the home directory, and the budget settings from the config file and the environment. It depends on [`damper`](../damper/README.md) only, with `serde_json` and `toml` ([ADR xnuu](../../docs/adr/2026-12-16-002606-xnuu-damper-one-machine-wide-budget-of-memory-and-disk-with-permi.md)).

## Use

```rust
let place = damper_fs::Place::here()?;                       // ~/.chrysopoet/damper/
let spec = damper_fs::read_budget(&place, &[])?;             // default, config.toml, DAMPER_*
let damper = damper::Damper::new(place.ledger(), system, spec);
```

| Item | Does |
|---|---|
| `Place::here()`, `Place::for_home(home)` | damper's folder: `~/.chrysopoet/damper/`, or under another home |
| `Place::ledger()`, `Place::config()` | The ledger in `ledger/`, and the path of `config.toml` |
| `FileLedger::at(dir)` | A ledger in any folder; every process that opens the same folder shares it |
| `read_budget(place, overrides)` | The budget: the default, then `config.toml`, then `DAMPER_MEMORY`, `DAMPER_MEMORY_RESERVE`, `DAMPER_DISK`, `DAMPER_DISK_RESERVE`, then the overrides. A later source wins |
| `read_budget_with(place, overrides, env)` | The same, with the environment read through `env` |

## Formats

- **The ledger folder** holds `lock`, locked for the length of one decision (a wait of up to 5 s, then `LedgerBusy`), and `permits/`, with one `<id>.json` per permit. A permit held by an open lock has `<id>.lock` beside it, locked by its holder for as long as the permit lives; the system releases that lock when the holder ends, however it ends. A record is written to a temporary file and renamed, so a reader never sees half of one. A record that cannot be read is `LedgerCorrupt`, and `clear` removes it.
- **`config.toml`** holds any of `memory`, `memory_reserve`, `disk` and `disk_reserve`, each a string such as `"12GiB"` or `"50%"`, or a number of bytes. Another key is refused, so a typing error is never ignored. `damper schema` prints its JSON Schema.
- **An error names its source:** the config file's path, the variable or the override.

## Test

`tests/fs.rs` runs the ledger contract on real folders, admits from 16 threads at once against one budget, frees the permit of a process that is killed, removes a record that cannot be read, and checks the order of the settings.
