//! Small, fixed v1 wire format. Only validated ASCII IDs, enum labels,
//! booleans, integers and null are interpolated; no free-form strings.
use quotascope::{Comparison, Run};
use std::fmt::Write;

fn optional(n: Option<u64>) -> String {
    n.map_or_else(|| "null".into(), |v| v.to_string())
}

pub fn text(c: &Comparison) -> String {
    let l = c.limits;
    let mut out = format!(
        "QuotaScope  |  {} requests  |  {} TPM  /  {} RPM  /  {} slots  /  {} ms FIFO budget\n\n",
        c.immediate.summary.total, l.tpm, l.rpm, l.concurrency, l.max_wait_ms
    );
    out.push_str(
        "Policy       Done  Throttled  Expired  Oversized  p95 wait  p95 latency  Tokens\n",
    );
    for (name, s) in [
        ("Immediate", &c.immediate.summary),
        ("FIFO", &c.queued.summary),
    ] {
        writeln!(
            out,
            "{name:<10} {:>6} {:>10} {:>8} {:>10} {:>9} {:>12} {:>7}",
            s.completed,
            s.throttled,
            s.expired,
            s.oversized,
            optional(s.p95_wait_ms),
            optional(s.p95_latency_ms),
            s.admitted_tokens
        )
        .unwrap();
    }
    out.push_str("\nTimes in ms. Percentiles count completed requests only. No retries.\n");
    out
}

pub fn json(c: &Comparison, detailed: bool) -> String {
    let l = c.limits;
    let mut out = format!(
        r#"{{"schema_version":1,"limits":{{"tpm":{},"rpm":{},"concurrency":{},"max_wait_ms":{}}},"immediate":"#,
        l.tpm, l.rpm, l.concurrency, l.max_wait_ms
    );
    write_run(&mut out, &c.immediate, detailed);
    out.push_str(",\"queued\":");
    write_run(&mut out, &c.queued, detailed);
    out.push_str("}\n");
    out
}

fn write_run(out: &mut String, run: &Run, detailed: bool) {
    let s = &run.summary;
    write!(
        out,
        concat!(
            r#"{{"summary":{{"total":{},"completed":{},"throttled":{},"expired":{},"oversized":{},"#,
            r#""peak_in_flight":{},"admitted_tokens":{},"p95_wait_ms":{},"p95_latency_ms":{},"makespan_ms":{}}}"#
        ),
        s.total, s.completed, s.throttled, s.expired, s.oversized,
        s.peak_in_flight, s.admitted_tokens, optional(s.p95_wait_ms),
        optional(s.p95_latency_ms), s.makespan_ms,
    ).unwrap();
    if detailed {
        out.push_str(",\"records\":[");
        for (i, row) in run.records.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let b = row.blockers;
            write!(
                out,
                concat!(
                    r#"{{"id":"{}","arrival_ms":{},"tokens":{},"duration_ms":{},"start_ms":{},"end_ms":{},"#,
                    r#""outcome":"{}","blockers":{{"tpm":{},"rpm":{},"concurrency":{},"fifo":{}}}}}"#
                ),
                row.id, row.arrival_ms, row.tokens, row.duration_ms,
                optional(row.start_ms), row.end_ms, row.outcome.as_str(),
                b.tpm, b.rpm, b.concurrency, b.fifo,
            ).unwrap();
        }
        out.push(']');
    }
    out.push('}');
}
