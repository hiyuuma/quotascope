mod output;

use quotascope::{compare, parse_trace, report, Limits, MAX_INPUT_BYTES};
use std::collections::HashSet;
use std::fs::File;
use std::io::{self, Read, Write};
use std::process::ExitCode;

const HELP: &str = "\
QuotaScope — offline LLM quota replay

Usage: quotascope [TRACE.csv|-] [OPTIONS]
       quotascope --help | --version

Omit TRACE to run the built-in burst. Use - for standard input.
CSV header: id,arrival_ms,tokens,duration_ms

  --tpm N           Tokens per rolling minute          [10000]
  --rpm N           Requests per rolling minute        [6]
  --concurrency N   Maximum in-flight requests         [2]
  --max-wait-ms N   Inclusive FIFO queue deadline      [60000]
  --format FORMAT   text | json | summary | html       [text]
                    summary is JSON without per-request records
  -h, --help        Show this message
  -V, --version     Show version

Examples:
  quotascope --format html > report.html
  quotascope examples/burst.csv --concurrency 4 --format summary
  quotascope - --tpm 5000 --max-wait-ms 2000 --format json < examples/burst.csv
";

fn read_trace(reader: impl Read) -> Result<String, String> {
    let mut data = String::new();
    reader
        .take((MAX_INPUT_BYTES + 1) as u64)
        .read_to_string(&mut data)
        .map_err(|e| format!("cannot read UTF-8 trace: {e}"))?;
    Ok(data)
}

fn run() -> Result<String, String> {
    let mut args = std::env::args_os().skip(1).map(|arg| {
        arg.into_string()
            .map_err(|_| "arguments must be UTF-8".to_owned())
    });
    let mut limits = Limits::default();
    let mut path = None;
    let mut format = "text".to_owned();
    let mut seen = HashSet::new();
    while let Some(arg) = args.next() {
        let flag = arg?;
        match flag.as_str() {
            "-h" | "--help" => return Ok(HELP.to_owned()),
            "-V" | "--version" => return Ok(format!("quotascope {}\n", env!("CARGO_PKG_VERSION"))),
            "--tpm" | "--rpm" | "--concurrency" | "--max-wait-ms" | "--format" => {}
            _ if flag != "-" && flag.starts_with('-') => {
                return Err(format!("unknown option: {flag}"));
            }
            _ => {
                if path.replace(flag).is_some() {
                    return Err("only one trace allowed".into());
                }
                continue;
            }
        }
        if !seen.insert(flag.clone()) {
            return Err(format!("duplicate option: {flag}"));
        }
        let value = args
            .next()
            .ok_or_else(|| format!("missing value for {flag}"))??;
        let invalid = |_| format!("invalid integer for {flag}");
        match flag.as_str() {
            "--tpm" => limits.tpm = value.parse().map_err(invalid)?,
            "--rpm" => limits.rpm = value.parse().map_err(invalid)?,
            "--concurrency" => limits.concurrency = value.parse().map_err(invalid)?,
            "--max-wait-ms" => limits.max_wait_ms = value.parse().map_err(invalid)?,
            "--format" => format = value,
            _ => unreachable!(),
        }
    }
    if !matches!(format.as_str(), "text" | "json" | "html" | "summary") {
        return Err("expected --format text, json, summary or html".into());
    }
    let data = match path.as_deref() {
        None => include_str!("../examples/burst.csv").to_owned(),
        Some("-") => read_trace(io::stdin().lock())?,
        Some(file) => read_trace(File::open(file).map_err(|e| format!("cannot open trace: {e}"))?)?,
    };
    let result = compare(&parse_trace(&data)?, limits)?;
    Ok(match format.as_str() {
        "json" | "summary" => output::json(&result, format == "json"),
        "html" => report::html(&result),
        _ => output::text(&result),
    })
}

fn main() -> ExitCode {
    let result = match run() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("quotascope: {e}\nTry 'quotascope --help' for usage.");
            return ExitCode::from(2);
        }
    };
    match io::stdout().lock().write_all(result.as_bytes()) {
        Err(e) if e.kind() != io::ErrorKind::BrokenPipe => {
            eprintln!("quotascope: cannot write output: {e}");
            ExitCode::FAILURE
        }
        _ => ExitCode::SUCCESS,
    }
}
