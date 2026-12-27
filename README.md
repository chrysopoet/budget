# damper

Resource budget. Decides whether the next piece of work may start on this machine, within one budget of memory and disk shared by every program that asks, and says what to drop first.

Part of the [chrysopoet](https://github.com/chrysopoet) family. The library and CLI are implemented. No release stage has been assigned.

## Why damper

For planned work, validate the footprint in the host and call `Damper::dispatch`
at execution time. Only `Dispatch::Ready` permits work. Hold its permit through
completion, including any cancellation cleanup. A wait reserves nothing. The
host sets a deadline and retries after a change. A refusal requires replanning.

Use `replay::schedule` for offline FIFO comparisons. Each operation holds its
peak for its full duration, including idle time. Count a set of shared pages once
only when its identity and size are established. Include uncertain pages in each
operation's private cost. Replay never grants a permit.

- **One budget for the whole machine.** Every program that asks shares one budget of memory and disk, kept in a ledger file: no daemon to run.
- **Freed when the holder dies.** A permit is held by an open lock that the system releases, or by a process and its start time, so a crash never leaks budget.
- **A refusal says what to drop.** It carries a constant reason, and the newest lower-class permits whose release would make room.
- **Speculation gives way.** Speculative work never takes the reserve kept for real work, and waits while memory is under pressure.
- **Reads the machine itself.** Memory pressure, physical memory, each holder's footprint and the free disk, without counting space the system may only purge later.

### How it works

A program asks before each unit of work, with its class, what it uses now and what the next units cost. [The core](crates/damper/README.md) decides from the budget, the machine's reading and the permits in the ledger, and runs nothing itself. The ledger is [a folder of files](crates/damper-fs/README.md) locked for each decision, so a program in any language can share it; the machine is read by [the macOS adapter](crates/damper-macos/README.md).

## Quick start

### Install

You need Rust 1.89 or newer, with `cargo`. Its behaviour is verified on macOS. Linux and Windows build, and the command reports that their machine cannot be read yet; Windows is checked only under Wine.

```sh
git clone https://github.com/chrysopoet/damper
cd damper
cargo install --path crates/damper-cli    # puts `damper` on your PATH
```

### Use

A program asks for a permit before a unit of work, and gives it back after:

```rust
use damper::{Admission, BudgetSpec, Class, Consumer, Cost, Damper, Request};
use damper_fs::FileLedger;
use damper_testkit::FakeSystem;

fn main() -> Result<(), damper::Error> {
    // A ledger of its own, and a stand-in for the machine. A program on macOS takes
    // `damper_fs::Place::here()?.ledger()` and `damper_macos::MacSystem::new(home)?`.
    let dir = std::env::temp_dir().join(format!("damper-quick-start-{}", std::process::id()));
    let damper = Damper::new(FileLedger::at(&dir), FakeSystem::new(), BudgetSpec::default());

    let each = Cost::new(512 << 20, 0); // 512 MiB of memory, no disk
    let request = Request::new(Consumer::parse("indexer")?, Class::Real, each);
    match damper.admit(&request)? {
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

From a shell, on macOS, a permit is held for the shell until it is released or the shell ends:

```sh
damper inspect
if answer=$(damper admit --pid "$$" --consumer indexer --each-memory 512MiB); then
    printf '%s\n' "$answer"
    id=$(printf '%s\n' "$answer" | awk 'NR == 1 {print $2}')
    trap 'damper release "$id"' EXIT
    # Do the work here.
else
    status=$?
    printf '%s\n' "$answer" >&2
    exit "$status"
fi
```

Exit 3 means no permit. Check the refusal, release any suggested permits only once their work ends, then retry. Without `--pid`, the parent process holds the permit. A short-lived wrapper can end too early. The library's `admit` holds a lock until release, drop or process exit. Use `admit_for` for another process.

On macOS, `inspect` leaves records intact. Admission and `list` reclaim ended permits and count uncertain ones. Footprint describes an observed process, separate from its estimate. Lock records have no stored start time. For a budget explanation add `--preview` to an admission without `--pid`. The real request checks again.

Restore unreadable records from backup or review **every** permit with `damper clear --preview --json`. To remove the entire reviewed set use `damper clear --yes --expect MARKER`. A changed selection requires fresh review. Plain `--yes` accepts the current set. Release and clear also work without macOS machine readings.

## Explore further

- **Commands and formats:** `damper --help` lists the commands, and `damper schema` prints the config file's form, every `--json` output and every error code. `cargo doc --open` documents the library.
- **Decisions:** the design is in [`docs/adr/`](docs/adr/), starting with [ADR xnuu](docs/adr/2026-12-16-002606-xnuu-damper-one-machine-wide-budget-of-memory-and-disk-with-permi.md).
- **Crates:** each has its own README in [`crates/`](crates/): [core](crates/damper/README.md), [file ledger and settings](crates/damper-fs/README.md), [macOS machine](crates/damper-macos/README.md), [command](crates/damper-cli/README.md), [test kit](crates/damper-testkit/README.md), [consumer test](crates/damper-consumer/README.md).

## License
