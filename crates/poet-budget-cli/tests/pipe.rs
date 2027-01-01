//! Keep the pipe in its own test process. A concurrent fork in this process
//! could briefly retain the read end while another thread launches `poet-budget`.

use std::process::Command;

#[test]
fn closed_output_exits_141() {
    let schema = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_poet-budget"));
        command.arg("schema");
        command
    };

    // Dropping one reader still permits the entire write to a second reader.
    let (reader, writer) = std::io::pipe().unwrap();
    let other = reader.try_clone().unwrap();
    drop(reader);
    let mut child = schema().stdout(writer).spawn().unwrap();
    let actual: serde_json::Value = serde_json::from_reader(other).unwrap();
    assert!(child.wait().unwrap().success());
    let expected: serde_json::Value =
        serde_json::from_str(include_str!("snapshots/schema.json")).unwrap();
    assert_eq!(actual, expected);

    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let status = schema().stdout(writer).status().unwrap();
    assert_eq!(status.code(), Some(141));
}
