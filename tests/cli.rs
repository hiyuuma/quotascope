use std::{
    io::Write,
    process::{Command, Output, Stdio},
};

fn cli(args: &[&str], stdin: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_quotascope"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn argument_errors_never_contaminate_stdout() {
    for args in [
        &["--minutely"][..],
        &["--tpm", "0"],
        &["--rpm", "-1"],
        &["--concurrency", "0"],
        &["--max-wait-ms"],
        &["--format", "xml"],
        &["--tpm", "5", "--tpm", "6"],
        &["-", "-"],
        &["file-does-not-exist.csv"],
    ] {
        let result = cli(args, b"");
        assert_eq!(result.status.code(), Some(2), "{args:?}");
        assert!(result.stdout.is_empty());
        assert!(!result.stderr.is_empty());
    }
}

#[test]
fn stdin_errors_give_location_without_echoing_id() {
    let result = cli(
        &["-"],
        b"id,arrival_ms,tokens,duration_ms\nsecret,0,?,100\n",
    );
    assert_eq!(result.status.code(), Some(2));
    assert!(result.stdout.is_empty());
    let error = String::from_utf8(result.stderr).unwrap();
    assert!(error.contains("line 2"));
    assert!(!error.contains("secret"));
    let invalid_utf8 = cli(&["-"], &[0xff]);
    assert_eq!(invalid_utf8.status.code(), Some(2));
}

#[test]
fn embedded_file_and_pipe_are_equivalent() {
    let demo = cli(&["--format", "json"], b"");
    let file = cli(&["examples/burst.csv", "--format", "json"], b"");
    let pipe = cli(
        &["--format", "json", "-"],
        include_bytes!("../examples/burst.csv"),
    );
    for result in [&demo, &file, &pipe] {
        assert!(result.status.success());
        assert!(result.stderr.is_empty());
    }
    assert_eq!(file.stdout, demo.stdout);
    assert_eq!(pipe.stdout, demo.stdout);
}

#[test]
fn text_html_and_help_have_distinct_outputs() {
    for (args, needle) in [
        (&[][..], "p95 latency"),
        (&["--help"], "Usage:"),
        (&["--version"], env!("CARGO_PKG_VERSION")),
        (&["--format", "html"], "<!doctype html>"),
    ] {
        let result = cli(args, b"");
        assert!(result.status.success());
        assert!(String::from_utf8(result.stdout).unwrap().contains(needle));
    }
}
