//! End-to-end tests of the `poet-budget` command: the real binary, a scratch home, the real
//! machine. Each checks the exit code, standard output, and the `--json` shape, which is validated
//! against the schema the command prints.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use poet_budget::{Admission, Budget, BudgetSpec, Class, Consumer, Cost, Request};
use poet_budget_fs::Place;
use poet_budget_testkit::FakeSystem;
use serde_json::Value as Json;

/// A home for one test, removed when it is dropped.
struct Machine {
    home: PathBuf,
}

impl Machine {
    fn new(label: &str) -> Machine {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let home = std::env::temp_dir().join(format!(
            "poet-budget-cli-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).unwrap();
        Machine {
            home: fs::canonicalize(&home).unwrap(),
        }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_poet-budget"));
        command
            .args(args)
            .env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env_remove("POET_BUDGET_ASSUME_TERMINAL")
            .env_remove("POET_BUDGET_MEMORY")
            .env_remove("POET_BUDGET_MEMORY_RESERVE")
            .env_remove("POET_BUDGET_DISK")
            .env_remove("POET_BUDGET_DISK_RESERVE")
            .stdin(Stdio::null());
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    /// Runs the command as if on a terminal, with `answer` typed.
    fn answer(&self, args: &[&str], answer: &str) -> Output {
        let mut child = self
            .command(args)
            .env("POET_BUDGET_ASSUME_TERMINAL", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(answer.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    }

    /// A budget coordinator on this home's ledger with a fake machine, to hold permits from the test itself.
    fn library(&self) -> Budget<poet_budget_fs::FileLedger, FakeSystem> {
        Budget::new(
            Place::for_home(&self.home).ledger(),
            FakeSystem::new(),
            BudgetSpec::default(),
        )
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.home);
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn schema() -> Json {
    let output = Command::new(env!("CARGO_BIN_EXE_poet-budget"))
        .arg("schema")
        .output()
        .unwrap();
    assert!(output.status.success());
    serde_json::from_slice(&output.stdout).expect("schema is JSON")
}

/// The problems of `value` against the schema at `pointer` in the schema document.
fn problems(pointer: &str, value: &Json) -> Vec<String> {
    let mut document = schema();
    let defs = document["$defs"].take();
    let mut one = document
        .pointer_mut(pointer)
        .unwrap_or_else(|| panic!("no schema at {pointer}"))
        .take();
    one["$defs"] = defs;
    let validator = jsonschema::validator_for(&one).expect("a valid schema");
    validator
        .iter_errors(value)
        .map(|e| e.to_string())
        .collect()
}

/// Checks a JSON value against the schema of one output, as `poet-budget schema` describes it.
fn assert_matches(output_name: &str, value: &Json) {
    let problems = problems(&format!("/outputs/{output_name}"), value);
    assert!(
        problems.is_empty(),
        "{output_name} does not match its schema: {problems:?}\n{value:#}"
    );
}

/// The JSON a command printed on standard output with `code`, checked against its schema.
fn json_out(output: &Output, code: i32, output_name: &str) -> Json {
    assert_eq!(
        output.status.code(),
        Some(code),
        "{}\n{}",
        stdout(output),
        stderr(output)
    );
    let value: Json = serde_json::from_slice(&output.stdout).expect("JSON on standard output");
    assert_matches(output_name, &value);
    value
}

/// The JSON error of a failed command: its exit code and its error code, checked against the schema.
/// The error ends standard error, after any prompt: on a real terminal the typed answer's echo ends
/// the prompt's line, which a pipe does not.
fn json_error(output: &Output, exit: i32, code: &str) -> Json {
    assert_eq!(output.status.code(), Some(exit), "{}", stderr(output));
    assert!(output.stdout.is_empty(), "nothing on standard output");
    let text = stderr(output);
    let line = &text[text.rfind("{\"error\"").unwrap_or(0)..];
    let value: Json = serde_json::from_str(line).expect("a JSON error");
    assert_matches("error", &value);
    assert_eq!(value["error"]["code"], code, "{value}");
    value
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn this_pid() -> String {
    std::process::id().to_string()
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn status_shows_headroom_budget_and_active_permits_in_text_and_json() {
    let machine = Machine::new("status");
    let path = machine.home.to_str().unwrap();

    let human_empty = machine.run(&["status", "--write-path", path]);
    assert_eq!(
        human_empty.status.code(),
        Some(0),
        "{}",
        stderr(&human_empty)
    );
    let out = stdout(&human_empty);
    assert!(out.contains("Machine:"), "{out}");
    assert!(out.contains("Memory:"), "{out}");
    assert!(out.contains("Disk:"), "{out}");
    assert!(out.contains("headroom;"), "{out}");
    assert!(out.contains("Permits:  none active"), "{out}");

    let json_empty = json_out(
        &machine.run(&["status", "--write-path", path, "--memory", "2GiB", "--json"]),
        0,
        "status",
    );
    assert_eq!(json_empty["settings"]["memory"], "2GiB");
    assert_eq!(json_empty["budget"]["memory"], 2u64 << 30);
    assert_eq!(json_empty["headroom"]["memory"], 2u64 << 30);
    assert_eq!(
        json_empty["headroom"]["speculative_memory"],
        (2u64 << 30) - (512u64 << 20)
    );
    assert_eq!(json_empty["permits"], Json::Array(vec![]));

    let admitted = json_out(
        &machine.run(&[
            "admit",
            "--json",
            "--consumer",
            "eval-worker",
            "--each-memory",
            "1MiB",
            "--pid",
            &this_pid(),
        ]),
        0,
        "admit",
    );
    let id = admitted["permit"]["id"].as_str().unwrap().to_string();

    let human_active = machine.run(&["status", "--memory", "2GiB"]);
    assert_eq!(
        human_active.status.code(),
        Some(0),
        "{}",
        stderr(&human_active)
    );
    let out = stdout(&human_active);
    assert!(out.contains("Permits:  1 active"), "{out}");
    assert!(out.contains(&id), "{out}");
    assert!(out.contains("eval-worker"), "{out}");

    let json_active = json_out(
        &machine.run(&["status", "--memory", "2GiB", "--json"]),
        0,
        "status",
    );
    assert_eq!(json_active["used"]["memory"], 1u64 << 20);
    assert_eq!(
        json_active["headroom"]["memory"],
        (2u64 << 30) - (1u64 << 20)
    );
    assert_eq!(json_active["permits"][0]["id"], id.as_str());

    json_out(&machine.run(&["release", &id, "--json"]), 0, "release");
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn status_admit_and_release_print_json_that_matches_the_schema() {
    let machine = Machine::new("admit");
    let path = machine.home.to_str().unwrap();
    json_error(
        &machine.run(&[
            "status",
            "--write-path",
            machine.home.join("absent").to_str().unwrap(),
            "--json",
        ]),
        1,
        "system_unreadable",
    );
    let preview = json_out(
        &machine.run(&[
            "admit",
            "--preview",
            "--write-path",
            path,
            "--consumer",
            "indexer",
            "--each-memory",
            "1MiB",
            "--json",
        ]),
        0,
        "admit_preview",
    );
    assert_eq!(preview["additional"]["memory"], 1 << 20);
    assert_eq!(preview["fits"], true);
    let inspected = json_out(&machine.run(&["inspect", "--json"]), 0, "inspect");
    assert_eq!(inspected["permits"], Json::Array(vec![]));
    let status = json_out(
        &machine.run(&["status", "--write-path", path, "--json"]),
        0,
        "status",
    );
    assert_eq!(status["permits"], Json::Array(vec![]));
    assert!(status["machine"]["memory_total"].as_u64().unwrap() > 0);
    assert!(status["budget"]["memory"].as_u64().unwrap() > 0);

    let admitted = json_out(
        &machine.run(&[
            "admit",
            "--json",
            "--consumer",
            "indexer",
            "--each-memory",
            "1MiB",
            "--units",
            "2",
            "--pid",
            &this_pid(),
        ]),
        0,
        "admit",
    );
    assert_eq!(admitted["admitted"], true);
    assert_eq!(admitted["permit"]["memory"], 2 << 20);
    assert_eq!(admitted["permit"]["holder"]["kind"], "process");
    let id = admitted["permit"]["id"].as_str().unwrap().to_string();

    let status = json_out(&machine.run(&["status", "--json"]), 0, "status");
    assert_eq!(status["permits"][0]["id"], id.as_str());
    assert!(status["permits"][0]["footprint"].as_u64().unwrap() > 0);
    assert_eq!(status["used"]["memory"], 2 << 20);
    let text = machine.run(&["status"]);
    assert!(stdout(&text).contains(&id), "{}", stdout(&text));

    let released = json_out(&machine.run(&["release", &id, "--json"]), 0, "release");
    assert_eq!(released["released"], id.as_str());
    let status = json_out(&machine.run(&["status", "--json"]), 0, "status");
    assert_eq!(status["permits"], Json::Array(vec![]));
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_refusal_prints_its_reason_on_standard_output_and_exits_3() {
    let machine = Machine::new("refused");
    let args = [
        "admit",
        "--consumer",
        "indexer",
        "--each-memory",
        "2GiB",
        "--memory",
        "1GiB",
        "--pid",
        &this_pid(),
    ];
    let refused = json_out(&machine.run(&[&args[..], &["--json"]].concat()), 3, "admit");
    assert_eq!(refused["admitted"], false);
    assert_eq!(refused["reason"], "too_large");
    let text = machine.run(&args);
    assert_eq!(text.status.code(), Some(3));
    assert!(stdout(&text).contains("refused"), "{}", stdout(&text));
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_permit_bound_to_a_process_is_freed_when_the_process_is_killed() {
    let machine = Machine::new("killed");
    let mut sleeper = Command::new("/bin/sleep").arg("60").spawn().unwrap();
    let admitted = json_out(
        &machine.run(&[
            "admit",
            "--json",
            "--consumer",
            "job",
            "--each-memory",
            "1MiB",
            "--pid",
            &sleeper.id().to_string(),
        ]),
        0,
        "admit",
    );
    assert_eq!(admitted["permit"]["holder"]["pid"], sleeper.id());
    let status = json_out(&machine.run(&["status", "--json"]), 0, "status");
    assert_eq!(status["permits"].as_array().unwrap().len(), 1);

    sleeper.kill().unwrap();
    sleeper.wait().unwrap();
    let status = json_out(&machine.run(&["status", "--json"]), 0, "status");
    assert_eq!(status["permits"], Json::Array(vec![]));

    json_error(
        &machine.run(&[
            "admit",
            "--json",
            "--consumer",
            "job",
            "--each-memory",
            "1MiB",
            "--pid",
            &sleeper.id().to_string(),
        ]),
        2,
        "no_such_process",
    );
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
#[test]
fn another_system_is_reported_as_unsupported() {
    let machine = Machine::new("unsupported");
    json_error(&machine.run(&["status", "--json"]), 1, "unsupported_system");
    json_error(
        &machine.run(&[
            "admit",
            "--json",
            "--consumer",
            "a",
            "--each-memory",
            "1MiB",
        ]),
        1,
        "unsupported_system",
    );
}

#[test]
fn release_and_clear_work_on_the_ledger_alone() {
    let machine = Machine::new("ledger");
    let selection = json_out(
        &machine.run(&["clear", "--preview", "--json"]),
        0,
        "clear_preview",
    );
    let marker = selection["marker"].as_str().unwrap();
    let library = machine.library();
    let request = Request::new(
        Consumer::parse("held").unwrap(),
        Class::Real,
        Cost::new(1 << 20, 0),
    );
    let Admission::Admitted(first) = library.admit(&request).unwrap() else {
        panic!("refused")
    };
    json_error(
        &machine.run(&["clear", "--yes", "--expect", marker, "--json"]),
        2,
        "invalid_request",
    );
    assert_eq!(library.selection().unwrap().entries.len(), 1);
    let Admission::Admitted(_second) = library.admit(&request).unwrap() else {
        panic!("refused")
    };

    let released = json_out(
        &machine.run(&["release", first.id().as_str(), "--json"]),
        0,
        "release",
    );
    assert_eq!(released["released"], first.id().as_str());
    let missing = json_error(
        &machine.run(&["release", first.id().as_str(), "--json"]),
        2,
        "no_such_permit",
    );
    assert!(missing["error"]["message"]
        .as_str()
        .unwrap()
        .contains("poet-budget status"));
    let text = machine.run(&["release", first.id().as_str()]);
    assert_eq!(text.status.code(), Some(2));
    assert!(
        stderr(&text).starts_with("poet-budget: "),
        "{}",
        stderr(&text)
    );
    json_error(
        &machine.run(&["release", "NOT-AN-ID", "--json"]),
        2,
        "no_such_permit",
    );

    let cleared = json_out(&machine.run(&["clear", "--yes", "--json"]), 0, "clear");
    assert_eq!(cleared["removed"], 1);
    assert!(library.list().unwrap().permits.is_empty());
}

#[test]
fn clear_asks_for_the_word_and_stops_without_a_terminal() {
    let machine = Machine::new("clear");
    let library = machine.library();
    let request = Request::new(
        Consumer::parse("held").unwrap(),
        Class::Real,
        Cost::new(1, 0),
    );
    let Admission::Admitted(_permit) = library.admit(&request).unwrap() else {
        panic!("refused")
    };

    let refused = json_error(&machine.run(&["clear", "--json"]), 2, "no_terminal");
    assert!(refused["error"]["message"]
        .as_str()
        .unwrap()
        .contains("--yes"));
    json_error(
        &machine.answer(&["clear", "--json"], "yes\n"),
        2,
        "not_confirmed",
    );
    json_error(
        &machine.answer(&["clear", "--json"], ""),
        2,
        "not_confirmed",
    );
    assert_eq!(library.list().unwrap().permits.len(), 1, "nothing removed");

    let typed = machine.answer(&["clear", "--json"], "permits\n");
    assert!(
        stderr(&typed).contains("Type 'permits'"),
        "{}",
        stderr(&typed)
    );
    let cleared = json_out(&typed, 0, "clear");
    assert_eq!(cleared["removed"], 1);
}

#[test]
fn a_bad_request_is_refused_with_exit_2_before_the_machine_is_read() {
    let machine = Machine::new("bad");
    for (args, code) in [
        (
            &["admit", "--consumer", "a", "--each-memory", "50%"][..],
            "invalid_request",
        ),
        (
            &["admit", "--consumer", "a b", "--each-memory", "1MiB"][..],
            "invalid_request",
        ),
        (
            &[
                "admit",
                "--consumer",
                "a",
                "--each-memory",
                "1MiB",
                "--class",
                "urgent",
            ][..],
            "invalid_request",
        ),
        (&["admit", "--consumer", "a"][..], "usage"),
        (&["frobnicate"][..], "usage"),
        (&[][..], "usage"),
    ] {
        let output = machine.run(&[&["--json"], args].concat());
        json_error(&output, 2, code);
    }
}

#[test]
fn a_usage_error_is_json_wherever_json_is_asked_for_and_one_line_otherwise() {
    let machine = Machine::new("usage");
    json_error(&machine.run(&["admit", "--json", "--bogus"]), 2, "usage");
    let text = machine.run(&["admit", "--bogus"]);
    assert_eq!(text.status.code(), Some(2));
    assert_eq!(stderr(&text).lines().count(), 1, "{}", stderr(&text));
    assert!(stderr(&text).starts_with("poet-budget: "));
}

#[test]
fn help_and_version_go_to_standard_output() {
    let machine = Machine::new("help");
    let help = machine.run(&["--help"]);
    assert_eq!(help.status.code(), Some(0));
    assert!(stdout(&help).contains("Start here"));
    let version = machine.run(&["--version"]);
    assert_eq!(version.status.code(), Some(0));
    assert!(stdout(&version).contains(env!("CARGO_PKG_VERSION")));
}

/// The config file's schema and the parser that reads it accept and refuse the same values.
#[test]
fn the_config_schema_and_the_parser_agree() {
    let machine = Machine::new("config");
    let place = Place::for_home(&machine.home);
    fs::create_dir_all(place.root()).unwrap();
    let samples: [(&str, Json); 18] = [
        ("\"12GiB\"", Json::from("12GiB")),
        ("\"512 MiB\"", Json::from("512 MiB")),
        ("\"4096B\"", Json::from("4096B")),
        ("\"1048576\"", Json::from("1048576")),
        ("\"0\"", Json::from("0")),
        ("\"50%\"", Json::from("50%")),
        ("\" 100 % \"", Json::from(" 100 % ")),
        ("\"0%\"", Json::from("0%")),
        ("\"101%\"", Json::from("101%")),
        ("\"12GB\"", Json::from("12GB")),
        ("\"lots\"", Json::from("lots")),
        ("\"\"", Json::from("")),
        ("\"-1\"", Json::from("-1")),
        ("1073741824", Json::from(1_073_741_824u64)),
        ("0", Json::from(0)),
        ("-1", Json::from(-1)),
        ("1.5", Json::from(1.5)),
        ("true", Json::from(true)),
    ];
    for (toml_value, json_value) in samples {
        fs::write(place.config(), format!("memory_reserve = {toml_value}\n")).unwrap();
        let parsed = poet_budget_fs::read_budget_with(&place, &[], |_| None).is_ok();
        let valid = problems(
            "/input/config",
            &serde_json::json!({ "memory_reserve": json_value }),
        )
        .is_empty();
        assert_eq!(
            parsed, valid,
            "{toml_value}: parser {parsed}, schema {valid}"
        );
    }
    fs::write(place.config(), "memroy = \"1%\"\n").unwrap();
    assert!(poet_budget_fs::read_budget_with(&place, &[], |_| None).is_err());
    assert!(!problems("/input/config", &serde_json::json!({ "memroy": "1%" })).is_empty());
}

#[test]
fn the_schema_lists_every_output_and_error_code_and_matches_its_snapshot() {
    let document = schema();
    let snapshot = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/snapshots/schema.json");
    let text = format!("{}\n", serde_json::to_string_pretty(&document).unwrap());
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        fs::create_dir_all(snapshot.parent().unwrap()).unwrap();
        fs::write(&snapshot, &text).unwrap();
    }
    let stored = fs::read_to_string(&snapshot)
        .expect("a stored snapshot; run with UPDATE_SNAPSHOTS=1 to write it");
    assert_eq!(
        text, stored,
        "the schema changed; if intended, run with UPDATE_SNAPSHOTS=1"
    );
    assert_eq!(
        document["$schema"],
        "https://json-schema.org/draft/2020-12/schema"
    );
    for output in ["status", "admit", "release", "clear", "error"] {
        assert!(
            !document["outputs"][output].is_null(),
            "no schema for {output}"
        );
    }
    assert!(document["outputs"]["list"].is_null());
    let codes = &document["$defs"]["error"]["properties"]["error"]["properties"]["code"]["enum"];
    for code in [
        "usage",
        "unsupported_system",
        "no_such_permit",
        "ledger_busy",
    ] {
        assert!(
            codes.as_array().unwrap().iter().any(|c| c == code),
            "{code} missing from {codes}"
        );
    }
}
