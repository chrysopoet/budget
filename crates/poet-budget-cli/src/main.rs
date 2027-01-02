//! The `poet-budget` command: shows a status overview, lists the machine-wide budget and its
//! permits, admits work for a process, releases a permit and clears them all. It parses arguments,
//! calls the `poet-budget` library and prints the answer, following the command-line rules of the
//! principles: results on standard output, everything else on standard error, `--json` for scripts,
//! and prompts only on a terminal.

mod error;
mod output;
mod prompt;
mod schema;

use std::ffi::OsString;
use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use poet_budget::{
    Admission, Amount, BudgetSpec, Class, Consumer, Cost, Damper, Error, Field, NoSystem, PermitId,
    Request,
};
use poet_budget_fs::{FileLedger, Place};
#[cfg(target_os = "linux")]
use poet_budget_linux::LinuxSystem as NativeSystem;
#[cfg(not(target_os = "linux"))]
use poet_budget_macos::MacSystem as NativeSystem;

use error::{CliError, EXIT_REFUSED};
use output::Answer;

/// The exit code when standard output is closed before everything was written.
const EXIT_OUTPUT_CLOSED: u8 = 141;

/// When set to `1`, the session is treated as a terminal, so tests can answer prompts through a
/// pipe. For tests only.
const ASSUME_TERMINAL: &str = "POET_BUDGET_ASSUME_TERMINAL";

/// The root help ends with this: what the product is for, and how to start. A test checks that each
/// command in it is a real command, so it cannot go stale unseen.
const START_HERE: &str =
    "Start here: every program on this machine that asks poet-budget shares one budget of memory and
disk. A program asks before it starts work, and gets a permit or a refusal that says what to drop.

  poet-budget status                                       machine headroom, budget and active permits
  poet-budget list                                         the budget, the machine and every permit
  poet-budget admit --consumer indexer --each-memory 2GiB  ask for 2 GiB for the calling shell
  poet-budget release ID                                   give a permit back

`poet-budget schema` prints the config file's form, the JSON of every --json output, and every error code.";

#[derive(Parser)]
#[command(
    name = "poet-budget",
    version,
    about = "One machine-wide budget of memory and disk: admits work, or says what to drop first",
    after_help = START_HERE
)]
struct Cli {
    /// Print the result, or the error, as JSON.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

/// The budget settings a command may override. Each is a size such as 12GiB, or a percentage such
/// as 50%. Without a flag, the setting comes from POET_BUDGET_<SETTING>, then the config file, then
/// the default.
#[derive(Args)]
struct BudgetArgs {
    /// The memory budget: a size, or a percentage of physical memory. Default 50%.
    #[arg(long, value_name = "AMOUNT")]
    memory: Option<String>,
    /// The part of the memory budget only real work may use: a size, or a percentage of the memory
    /// budget. Default 25%.
    #[arg(long, value_name = "AMOUNT")]
    memory_reserve: Option<String>,
    /// The disk budget: a size, or a percentage of the free disk. Default 10%.
    #[arg(long, value_name = "AMOUNT")]
    disk: Option<String>,
    /// The part of the disk budget only real work may use, and the free disk no permit may take: a
    /// size, or a percentage of the disk budget. Default 25%.
    #[arg(long, value_name = "AMOUNT")]
    disk_reserve: Option<String>,
}

impl BudgetArgs {
    /// The flags given, as overrides for the library: the setting, its text, and the flag's name.
    fn overrides(&self) -> Vec<(Field, &str, &'static str)> {
        [
            (Field::Memory, &self.memory, "--memory"),
            (
                Field::MemoryReserve,
                &self.memory_reserve,
                "--memory-reserve",
            ),
            (Field::Disk, &self.disk, "--disk"),
            (Field::DiskReserve, &self.disk_reserve, "--disk-reserve"),
        ]
        .into_iter()
        .filter_map(|(field, text, flag)| text.as_deref().map(|text| (field, text, flag)))
        .collect()
    }
}

#[derive(Subcommand)]
enum Command {
    /// Show an overview of machine RAM/disk headroom, configured budget and reserves, and active
    /// permits in the ledger. Permits whose holders have ended are freed first.
    Status {
        /// Existing path on the volume whose disk headroom and budget to show.
        #[arg(long)]
        write_path: Option<PathBuf>,
        #[command(flatten)]
        budget: BudgetArgs,
    },
    /// Inspect live, ended, uncertain and unreadable permits without reclaiming them (macOS and Linux).
    Inspect,
    /// Show the budget in bytes, the machine's memory, pressure and free disk, and every live
    /// permit. Permits whose holders have ended are freed first. On macOS and Linux the budget
    /// settings come from the flags, POET_BUDGET_<SETTING>, then ~/.chrysopoet/budget/config.toml
    /// (its form: `poet-budget schema`).
    List {
        /// Existing path on the volume whose disk budget and totals to show.
        #[arg(long)]
        write_path: Option<PathBuf>,
        #[command(flatten)]
        budget: BudgetArgs,
    },
    /// Ask to start work for a process. Prints the permit, or the refusal with its reason and the
    /// permits to drop first, and exits 3 when refused. The permit is bound to the process and its
    /// start time: it is freed by `poet-budget release`, or when the process ends. Sizes are bytes,
    /// or a number with B, KiB, MiB, GiB or TiB. Available on macOS and Linux.
    Admit {
        /// Existing path on the volume this work writes to. Defaults to the home volume.
        #[arg(long)]
        write_path: Option<PathBuf>,
        /// Explain the current decision without reserving or reclaiming permits.
        #[arg(long, conflicts_with = "pid")]
        preview: bool,
        /// Who asks: 1 to 64 letters, digits, '.', '_' or '-', starting with a letter or digit.
        #[arg(long)]
        consumer: String,
        /// real work, or speculative work, which only gets what real work leaves and is refused under
        /// memory pressure.
        #[arg(long, default_value = "real", value_name = "CLASS")]
        class: String,
        /// The memory each unit of work needs. Default 0; --each-memory, --each-disk or both is
        /// needed.
        #[arg(long, value_name = "SIZE", required_unless_present = "each_disk")]
        each_memory: Option<String>,
        /// The disk each unit of work needs. Default 0.
        #[arg(long, value_name = "SIZE")]
        each_disk: Option<String>,
        /// How many units to start.
        #[arg(long, default_value_t = 1)]
        units: u32,
        /// The memory the consumer already uses, as it measures it. It replaces the consumer's
        /// permits in the total when it is larger.
        #[arg(long, default_value = "0", value_name = "SIZE")]
        now_memory: String,
        /// The disk the consumer already uses, as it measures it.
        #[arg(long, default_value = "0", value_name = "SIZE")]
        now_disk: String,
        /// The process that holds the permit. Default: the process that ran poet-budget, such as
        /// the calling shell or program.
        #[arg(long)]
        pid: Option<u32>,
        #[command(flatten)]
        budget: BudgetArgs,
    },
    /// Give a permit back by its id, whoever holds it.
    Release {
        /// The permit's id, as `poet-budget list` shows it.
        id: String,
    },
    /// Remove every permit, whoever holds it. Asks for 'permits' to be typed, unless --yes is given.
    Clear {
        /// Print the selection and its change marker without deleting anything.
        #[arg(long,conflicts_with_all=["yes","expect"])]
        preview: bool,
        /// Require the marker from clear --preview. Use with --yes for scripts.
        #[arg(long)]
        expect: Option<String>,
        /// Do not ask. Needed when there is no terminal to ask on.
        #[arg(long)]
        yes: bool,
    },
    /// Print the JSON Schema of the config file and of every --json output, with every error code
    /// and refusal reason. Always JSON, so a script or a model can read the interface from the
    /// program itself.
    Schema,
}

/// What a command ended with: an answer, or a refusal, which is also an answer but exits 3.
enum Outcome {
    Done(Answer),
    Refused(Answer),
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => return parse_failure(error, wants_json(std::env::args_os())),
    };
    let as_json = cli.json;
    let render = |answer: &Answer| {
        if as_json {
            output::json_text(&answer.json)
        } else {
            answer.text.clone()
        }
    };
    match run(cli.command) {
        Ok(Outcome::Done(answer)) => write_out(&render(&answer)),
        Ok(Outcome::Refused(answer)) => match write_out(&render(&answer)) {
            code if code == ExitCode::SUCCESS => ExitCode::from(EXIT_REFUSED),
            code => code,
        },
        Err(error) => {
            report(&error, as_json);
            ExitCode::from(error.exit_code())
        }
    }
}

/// Writes the result. A closed output, as when piped into `head`, is exit code 141, not a crash.
fn write_out(text: &str) -> ExitCode {
    let mut out = io::stdout().lock();
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => {
            ExitCode::from(EXIT_OUTPUT_CLOSED)
        }
        Err(error) => {
            let _ = writeln!(
                io::stderr(),
                "poet-budget: could not write the result: {error}"
            );
            ExitCode::from(1)
        }
    }
}

/// One line on standard error: `poet-budget: <message>`, or a JSON object with the error's code.
fn report(error: &CliError, as_json: bool) {
    let line = if as_json {
        serde_json::json!({ "error": { "code": error.code(), "message": error.to_string() } })
            .to_string()
    } else {
        format!("poet-budget: {error}")
    };
    let _ = writeln!(io::stderr(), "{line}");
}

/// Whether `--json` appears before `--` on the command line. Read from the arguments, not from
/// clap, so a usage error is reported as JSON even when clap cannot make sense of the rest.
fn wants_json(args: impl Iterator<Item = OsString>) -> bool {
    args.skip(1)
        .take_while(|arg| arg != "--")
        .any(|arg| arg == "--json")
}

/// Help and the version go to standard output with exit code 0. A usage error is reported like any
/// other error: one line, exit code 2.
fn parse_failure(error: clap::Error, as_json: bool) -> ExitCode {
    use clap::error::ErrorKind;
    match error.kind() {
        ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => write_out(&error.to_string()),
        kind => {
            let rendered = error.to_string();
            let first = rendered
                .lines()
                .next()
                .unwrap_or("")
                .trim_start_matches("error:")
                .trim();
            let message = if kind == ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand
                || first.is_empty()
            {
                "a command is needed; see --help".to_string()
            } else {
                format!("{first}; see --help")
            };
            report(&CliError::Usage(message), as_json);
            ExitCode::from(2)
        }
    }
}

/// Whether the user can be asked a question: standard input and standard error are both a terminal.
fn interactive() -> bool {
    std::env::var_os(ASSUME_TERMINAL).is_some_and(|value| value == "1")
        || (io::stdin().is_terminal() && io::stderr().is_terminal())
}

/// The user's home directory.
fn home() -> Result<PathBuf, CliError> {
    match std::env::home_dir() {
        Some(home) if !home.as_os_str().is_empty() => Ok(home),
        _ => Err(Error::NoHome.into()),
    }
}

/// The budget coordinator of this machine: the ledger in the home directory, the native system
/// with free disk defaulting to the home volume, and the budget from flags, the environment and the
/// config file.
fn machine_with_spec(
    budget: &BudgetArgs,
) -> Result<(Damper<FileLedger, NativeSystem>, BudgetSpec), CliError> {
    let home = home()?;
    let system = NativeSystem::new(&home)?;
    let place = Place::for_home(&home);
    let spec = poet_budget_fs::read_budget(&place, &budget.overrides())?;
    Ok((Damper::new(place.ledger(), system, spec), spec))
}

fn machine(budget: &BudgetArgs) -> Result<Damper<FileLedger, NativeSystem>, CliError> {
    Ok(machine_with_spec(budget)?.0)
}

/// The ledger alone: releasing and clearing read nothing of the machine, so they work on every
/// system.
fn ledger_only() -> Result<Damper<FileLedger, NoSystem>, CliError> {
    let place = Place::for_home(&home()?);
    Ok(Damper::new(place.ledger(), NoSystem, BudgetSpec::default()))
}

/// A size given to a flag: bytes, or a number with a binary unit. A percentage is refused.
fn size(text: &str, flag: &str) -> Result<u64, CliError> {
    match Amount::parse(text) {
        Ok(Amount::Bytes(bytes)) => Ok(bytes),
        Ok(Amount::Percent(_)) => Err(Error::InvalidRequest(format!(
            "{flag} is '{text}': a cost is a size, not a percentage"
        ))
        .into()),
        Err(detail) => Err(Error::InvalidRequest(format!("{flag}: {detail}")).into()),
    }
}

/// The process that ran this one.
#[cfg(unix)]
fn parent_pid() -> u32 {
    std::os::unix::process::parent_id()
}

/// No other system can be read yet, so no permit is bound there and the value is never used.
#[cfg(not(unix))]
fn parent_pid() -> u32 {
    0
}

fn run(command: Command) -> Result<Outcome, CliError> {
    match command {
        Command::Status { budget, write_path } => {
            let (damper, spec) = machine_with_spec(&budget)?;
            Ok(Outcome::Done(output::status(
                &damper.list_at(write_path.as_deref())?,
                &spec,
            )))
        }
        Command::Inspect => {
            let home = home()?;
            let damper = Damper::new(
                Place::for_home(&home).ledger(),
                NativeSystem::new(&home)?,
                BudgetSpec::default(),
            );
            Ok(Outcome::Done(output::inspection(&damper.inspect()?)))
        }
        Command::Schema => {
            let document = schema::document();
            Ok(Outcome::Done(Answer {
                text: output::pretty_json_text(&document),
                json: document,
            }))
        }
        Command::List { budget, write_path } => Ok(Outcome::Done(output::listed(
            &machine(&budget)?.list_at(write_path.as_deref())?,
        ))),
        Command::Admit {
            write_path,
            preview,
            consumer,
            class,
            each_memory,
            each_disk,
            units,
            now_memory,
            now_disk,
            pid,
            budget,
        } => {
            let mut request = Request::new(
                Consumer::parse(&consumer)?,
                Class::parse(&class)?,
                Cost::new(
                    size(each_memory.as_deref().unwrap_or("0"), "--each-memory")?,
                    size(each_disk.as_deref().unwrap_or("0"), "--each-disk")?,
                ),
            )
            .units(units)
            .now(Cost::new(
                size(&now_memory, "--now-memory")?,
                size(&now_disk, "--now-disk")?,
            ));
            request.write_path = write_path;
            let damper = machine(&budget)?;
            if preview {
                let result = damper.preview(&request)?;
                let answer = output::preview(&result);
                return Ok(if result.refusal.is_some() {
                    Outcome::Refused(answer)
                } else {
                    Outcome::Done(answer)
                });
            }
            Ok(
                match damper.admit_for(&request, pid.unwrap_or_else(parent_pid))? {
                    Admission::Admitted(record) => Outcome::Done(output::admitted(&record)),
                    Admission::Refused(refusal) => Outcome::Refused(output::refused(&refusal)),
                },
            )
        }
        Command::Release { id } => {
            let permit = PermitId::parse(&id)?;
            ledger_only()?.release(&permit)?;
            Ok(Outcome::Done(output::released(permit.as_str())))
        }
        Command::Clear {
            yes,
            preview,
            expect,
        } => {
            let damper = ledger_only()?;
            let reviewed = damper.selection()?;
            let (answer, marker) = output::selection(&reviewed);
            if preview {
                return Ok(Outcome::Done(answer));
            }
            let changed = || {
                Error::InvalidRequest(
                    "permits changed, run poet-budget clear --preview again".into(),
                )
            };
            if expect.is_some_and(|expected| expected != marker) {
                return Err(changed().into());
            }
            if !yes {
                if !interactive() {
                    return Err(CliError::NoTerminal("--yes"));
                }
                io::stderr().write_all(answer.text.as_bytes())?;
                let typed = prompt::confirm_clear(&mut io::stdin().lock(), &mut io::stderr())?;
                if !typed {
                    return Err(CliError::NotConfirmed);
                }
            }
            let removed = damper.clear_reviewed(&reviewed)?.ok_or_else(changed)?;
            Ok(Outcome::Done(output::cleared(removed)))
        }
    }
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    /// Every command the start-here text shows parses: its command names and its flags exist.
    #[test]
    fn the_start_here_text_shows_real_commands() {
        let commands: Vec<&str> = START_HERE
            .lines()
            .filter(|line| line.trim_start().starts_with("poet-budget "))
            // A command ends where its explanation begins: after two spaces.
            .map(|line| line.trim_start().split("  ").next().unwrap())
            .collect();
        assert!(commands.len() >= 4, "{commands:?}");
        for command in commands {
            let parsed = Cli::command().try_get_matches_from(command.split_whitespace());
            assert!(parsed.is_ok(), "'{command}' does not parse: {parsed:?}");
        }
    }

    #[test]
    fn the_root_help_ends_with_the_start_here_text() {
        let help = Cli::command().render_long_help().to_string();
        assert!(help.contains("Start here:"), "{help}");
        assert!(help.trim_end().ends_with("every error code."), "{help}");
    }

    /// Every command and flag has help text.
    #[test]
    fn every_command_and_argument_has_help_text() {
        fn check(command: &clap::Command, path: &str) {
            assert!(
                command.get_about().is_some(),
                "command '{path}' has no help text"
            );
            for arg in command.get_arguments() {
                let id = arg.get_id().as_str();
                if id == "help" || id == "version" {
                    continue;
                }
                assert!(arg.get_help().is_some(), "'{path} {id}' has no help text");
            }
            for sub in command.get_subcommands() {
                check(sub, &format!("{path} {}", sub.get_name()));
            }
        }
        check(&Cli::command(), "poet-budget");
    }

    #[test]
    fn the_command_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn a_cost_is_a_size_and_never_a_percentage() {
        assert_eq!(size("2GiB", "--each-memory").unwrap(), 2 << 30);
        assert_eq!(
            size("50%", "--each-memory").unwrap_err().code(),
            "invalid_request"
        );
        assert_eq!(
            size("lots", "--each-disk").unwrap_err().code(),
            "invalid_request"
        );
    }
}
