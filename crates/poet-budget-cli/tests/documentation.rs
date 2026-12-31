//! The documentation rules, checked on every test run: the main README is short and links every
//! component's README, every component has one, the README's Quick start program is the doc test of
//! the core crate, and the command example of the main README is run for real.

use std::fs;
use std::path::{Path, PathBuf};

/// The most lines the main README may have, as the README-shape decision sets it.
const MAX_MAIN_README_LINES: usize = 100;

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn main_readme() -> String {
    fs::read_to_string(repository().join("README.md")).expect("the main README")
}

/// The body of the first fenced block of `language` under the heading "### Use".
fn use_block(language: &str) -> String {
    let readme = main_readme();
    let after_heading = readme.split("### Use").nth(1).expect("a 'Use' heading");
    after_heading
        .split(&format!("```{language}\n"))
        .nth(1)
        .unwrap_or_else(|| panic!("a {language} block under the heading"))
        .split("\n```")
        .next()
        .expect("the end of the block")
        .to_string()
}

#[test]
fn the_main_readme_is_short() {
    let lines = main_readme().lines().count();
    assert!(
        lines <= MAX_MAIN_README_LINES,
        "the main README has {lines} lines; move detail to the README of the component that owns it"
    );
}

#[test]
fn every_component_has_a_readme_that_the_main_readme_links() {
    let main = main_readme();
    let mut names: Vec<String> = fs::read_dir(repository().join("crates"))
        .expect("read crates/")
        .filter_map(Result::ok)
        .filter(|entry| entry.path().join("Cargo.toml").exists())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names.len(), 7, "found {names:?}");
    for name in names {
        let readme = repository().join("crates").join(&name).join("README.md");
        let text = fs::read_to_string(&readme)
            .unwrap_or_else(|_| panic!("component {name} has no README.md"));
        assert!(
            text.trim().len() > 100,
            "the README of {name} is hardly written"
        );
        assert!(
            main.contains(&format!("(crates/{name}/README.md)")),
            "the main README does not link the README of {name}"
        );
    }
}

/// The Quick start program of the README is the doc test of the core crate, which `cargo test` runs.
#[test]
fn the_readme_program_is_the_doc_test_of_the_core() {
    let lib = fs::read_to_string(repository().join("crates/poet-budget/src/lib.rs")).unwrap();
    let doc: Vec<&str> = lib
        .lines()
        .take_while(|line| line.starts_with("//!"))
        .map(|line| {
            line.strip_prefix("//! ")
                .unwrap_or(line.trim_start_matches("//!"))
        })
        .collect();
    let doc = doc.join("\n");
    let example = doc
        .split("# Quick start")
        .nth(1)
        .expect("a Quick start section in the crate documentation")
        .split("```\n")
        .nth(1)
        .expect("a code block in it")
        .split("\n```")
        .next()
        .unwrap();
    assert_eq!(use_block("rust"), example);
}

/// The command example of the README runs, and each command in it succeeds.
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn the_command_example_of_the_main_readme_runs() {
    use std::process::{Command, Stdio};

    let home = std::env::temp_dir().join(format!("poet-budget-readme-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();

    // `poet-budget` is on the PATH, as the README's Install makes it.
    let binary = Path::new(env!("CARGO_BIN_EXE_poet-budget"));
    let path = format!(
        "{}:{}",
        binary.parent().unwrap().display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let output = Command::new("sh")
        .args(["-ec", &use_block("sh")])
        .env("HOME", &home)
        .env("PATH", &path)
        .stdin(Stdio::null())
        .output()
        .expect("run sh");
    let shown = String::from_utf8_lossy(&output.stdout).into_owned();
    let _ = fs::remove_dir_all(&home);
    assert!(
        output.status.success(),
        "the example failed:\n{shown}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(shown.contains("admitted"), "{shown}");
    assert!(shown.contains("released"), "{shown}");
}
