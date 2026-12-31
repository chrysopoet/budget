![budget — Leave room for the next task.](docs/banner.png)

# Chrysopoet Budget (`poet-budget`)

Machine-wide resource budget. Decides whether the next piece of work may start within one shared memory and disk budget across independent processes, and says what to drop first.

Part of the [chrysopoet](https://github.com/chrysopoet) family. Track: Go deeper (scale & multi-process coordination). Just checking if one model fits your Mac? Start with [chrysopoet/fit](https://github.com/chrysopoet/fit) (`poet fit`). Reach for `poet budget` when running multiple models, sandboxes, or evals concurrently.

Stage: public.

## Why poet-budget

- **One budget for the whole machine.** Every program shares one memory and disk ledger with no daemon to run.
- **Freed when the holder dies.** Permits are held by open OS locks or `(pid, start_time)` bindings, so crashes never leak budget.
- **Refusals say what to drop.** Each refusal carries a constant reason and the newest lower-class permits whose release makes room.
- **Speculation gives way.** Speculative work never takes the reserve kept for real work and pauses under memory pressure.
- **Reads the machine directly.** Measures physical memory, pressure, process footprints, and non-purgeable free disk.

### How it works

A program asks before each unit of work with its class, current usage, and next cost. [The core](crates/poet-budget/README.md) decides from the budget, machine reading, and active permits without spawning or killing processes. Permits live in [a locked ledger folder](crates/poet-budget-fs/README.md) shared across languages, while [macOS](crates/poet-budget-macos/README.md) and [Linux](crates/poet-budget-linux/README.md) adapters read host telemetry.

## Quick start

### Install

Requires Rust 1.89+ with `cargo` (macOS, or Linux with PSI and unified cgroup v2; Windows supports ledger-only commands).

```sh
git clone https://github.com/chrysopoet/budget
cd budget
cargo install --locked --path crates/poet-budget-cli   # puts `poet-budget` on your PATH (or invoke via `poet budget`)
```

### Use

Check headroom with `poet-budget status` (or `poet budget status`), then admit and release permits from the shell:

```sh
poet-budget status
if answer=$(poet-budget admit --pid "$$" --consumer indexer --each-memory 512MiB); then
    printf '%s\n' "$answer"
    id=$(printf '%s\n' "$answer" | awk 'NR == 1 {print $2}')
    trap 'poet-budget release "$id"' EXIT
    # Do the work here.
else
    status=$?
    printf '%s\n' "$answer" >&2
    exit "$status"
fi
```

Exit `3` means refused by the budget; release suggested lower-class permits once their work ends, then retry. From Rust:

```rust
use poet_budget::{Admission, BudgetSpec, Class, Consumer, Cost, Damper, Request};
use poet_budget_fs::FileLedger;
use poet_budget_testkit::FakeSystem;

fn main() -> Result<(), poet_budget::Error> {
    // A ledger of its own, and a stand-in for the machine. A program on macOS takes
    // `poet_budget_fs::Place::here()?.ledger()` and `poet_budget_macos::MacSystem::new(home)?`.
    let dir = std::env::temp_dir().join(format!("poet-budget-quick-start-{}", std::process::id()));
    let budget = Damper::new(FileLedger::at(&dir), FakeSystem::new(), BudgetSpec::default());

    let each = Cost::new(512 << 20, 0); // 512 MiB of memory, no disk
    let request = Request::new(Consumer::parse("indexer")?, Class::Real, each);
    match budget.admit(&request)? {
        Admission::Admitted(permit) => {
            println!("admitted as {}", permit.id());
            permit.release()?; // or let it drop
        }
        Admission::Refused(refusal) => println!("refused: {}", refusal.reason.code()),
    }
    std::fs::remove_dir_all(&dir).ok();
    Ok(())
}
```

## Explore further

- **Start here / Go further:** Start with [chrysopoet/fit](https://github.com/chrysopoet/fit) (`poet fit`) for single-model sizing; combine `poet-budget` with [chrysopoet/sandbox](https://github.com/chrysopoet/sandbox) and runnable recipes in [chrysopoet/examples](https://github.com/chrysopoet/examples).
- **Commands & schema:** `poet-budget --help` lists subcommands (`status`, `list`, `inspect`, `admit`, `release`, `clear`, `schema`), and `poet-budget schema` prints the JSON Schema for `~/.chrysopoet/budget/config.toml` and every `--json` output.
- **Design & state:** See [docs/STATE.md](docs/STATE.md) and [`docs/adr/machine-budget.md`](docs/adr/machine-budget.md).
- **Crates:** [core](crates/poet-budget/README.md), [file ledger & settings](crates/poet-budget-fs/README.md), [macOS adapter](crates/poet-budget-macos/README.md), [Linux adapter](crates/poet-budget-linux/README.md), [CLI](crates/poet-budget-cli/README.md), [testkit](crates/poet-budget-testkit/README.md), and [consumer tests](crates/poet-budget-consumer/README.md).

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
