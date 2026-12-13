//! Self-contained replay report. Only the request ID originates from free text.
//! The chart and ledger are bounded independently of the simulation size.

use crate::{Comparison, Record, Summary};

const PLOT_LIMIT: usize = 12;
const LEDGER_LIMIT: usize = 100;

/// Render a comparison as an offline page without JavaScript or external assets.
pub fn html(comparison: &Comparison) -> String {
    let limits = &comparison.limits;
    let immediate = &comparison.immediate.summary;
    let queued = &comparison.queued.summary;
    format!(
        r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'">
<title>LLM quota replay · QuotaScope</title>
<style>{STYLE}</style>
</head>
<body>
<header><div class="wrap mast">
<div class="brand"><svg viewBox="0 0 36 36" aria-hidden="true" width="34" height="34">
<rect width="36" height="36" rx="10" fill="#172b40"/>
<path d="M9 23V13M15 27V9M21 22V14M27 25V11" stroke="#73e7ce" stroke-width="3" stroke-linecap="round"/>
</svg>QuotaScope</div>
<nav aria-label="Report"><a href="#timeline">Timeline</a><a href="#ledger">Ledger</a></nav>
</div></header>
<main class="wrap">
<h1>LLM quota replay</h1>
<p class="intro">{total} {noun} · Rolling 60 s window · No retries</p>
<dl class="limits">
<div><dt>Tokens / min</dt><dd>{tpm}</dd></div>
<div><dt>Requests / min</dt><dd>{rpm}</dd></div>
<div><dt>Concurrency</dt><dd>{concurrency}</dd></div>
<div><dt>Max queue wait</dt><dd>{max_wait}</dd></div>
</dl>
<div class="policies">{left}{right}</div>
<p class="finding"><strong>{delta}</strong> {delay}</p>
<p class="note">Percentiles include completed requests only. Latency includes queue time and service time. A dash means no completions.</p>
{chart}
{ledger}
<footer>QuotaScope · Offline simulation · Real providers may count tokens and enforce quotas differently.</footer>
</main>
</body>
</html>
"##,
        total = grouped(immediate.total),
        noun = if immediate.total == 1 {
            "request"
        } else {
            "requests"
        },
        tpm = grouped(limits.tpm),
        rpm = grouped(limits.rpm),
        concurrency = grouped(limits.concurrency),
        max_wait = millis(limits.max_wait_ms),
        left = card("immediate", "Immediate", immediate),
        right = card("fifo", "FIFO queue", queued),
        delta = finding(immediate.completed, queued.completed),
        delay = queued.p95_wait_ms.map_or_else(
            || "FIFO has no completed requests to measure.".to_owned(),
            |wait| format!("FIFO p95 wait is {}.", millis(wait))
        ),
        chart = timeline(comparison),
        ledger = ledger(comparison),
    )
}

fn finding(baseline: usize, queued: usize) -> String {
    if baseline == queued {
        return "Both policies complete the same number of requests.".to_owned();
    }
    let n = baseline.abs_diff(queued);
    let change = if queued > baseline { "more" } else { "fewer" };
    let noun = if n == 1 { "request" } else { "requests" };
    format!("FIFO completes {} {change} {noun}.", grouped(n))
}

fn card(class: &str, name: &str, s: &Summary) -> String {
    let rate = if s.total > 0 {
        format!("{:.1}%", 100.0 * s.completed as f64 / s.total as f64)
    } else {
        "—".to_owned()
    };
    format!(
        r#"<section class="card {class}">
<h2><i class="dot"></i>{name}</h2>
<div class="score"><strong>{rate}</strong><span>{completed} of {total} completed</span></div>
<div class="track" aria-hidden="true"><i style="width:{width}%"></i></div>
<div class="counts"><span>Throttled <b>{throttled}</b></span><span>Expired <b>{expired}</b></span><span>Oversized <b>{oversized}</b></span></div>
<dl class="stats">
<div><dt>p95 latency</dt><dd>{latency}</dd></div>
<div><dt>p95 wait</dt><dd>{wait}</dd></div>
<div><dt>Peak in flight</dt><dd>{peak}</dd></div>
<div><dt>Admitted tokens</dt><dd>{tokens}</dd></div>
</dl>
<p class="span">Replay span <b>{span}</b></p></section>"#,
        completed = grouped(s.completed),
        total = grouped(s.total),
        width = percentage(s.completed as u64, s.total as u64),
        throttled = grouped(s.throttled),
        expired = grouped(s.expired),
        oversized = grouped(s.oversized),
        latency = optional_time(s.p95_latency_ms),
        wait = optional_time(s.p95_wait_ms),
        peak = grouped(s.peak_in_flight),
        tokens = grouped(s.admitted_tokens),
        span = millis(s.makespan_ms),
    )
}

// Both lanes for every displayed request share a time axis starting at t = 0.
// Scale to the displayed subset so later unseen events do not compress the plot.
fn timeline(c: &Comparison) -> String {
    let sample = c
        .immediate
        .records
        .iter()
        .zip(&c.queued.records)
        .take(PLOT_LIMIT);
    let horizon = sample
        .clone()
        .map(|(a, b)| a.end_ms.max(b.end_ms))
        .max()
        .unwrap_or(0);
    let mut rows = String::new();
    for (a, b) in sample.clone() {
        let id = escape(&a.id);
        rows.push_str(&format!(
            r#"<div class="row"><span class="label" title="{id}">{id}</span><div class="plot">{}{}</div></div>"#,
            lane(a, horizon, "immediate", "Immediate"),
            lane(b, horizon, "fifo", "FIFO"),
        ));
    }
    let end_label = if horizon == 0 {
        "All decisions at 0 ms".to_owned()
    } else {
        millis(horizon)
    };
    format!(
        r#"<section id="timeline" class="panel">
<h2>Request timeline</h2>
<p class="note">Requests shown · {} of {} in arrival order. Time runs from the trace origin to the last decision or completion shown.</p>
<div class="legend">
<span class="immediate"><i class="dot"></i>Immediate · upper</span>
<span class="fifo"><i class="dot"></i>FIFO · lower</span>
<span><i class="hatch"></i>Waiting</span><span><b class="cross">×</b>Did not run</span>
</div>
<div class="row axis"><span>Request</span><div><span>0 ms</span><span>{end_label}</span></div></div>
{rows}
</section>"#,
        sample.count(),
        grouped(c.immediate.summary.total),
    )
}

fn lane(record: &Record, horizon: u64, class: &str, name: &str) -> String {
    let arrival = percentage(record.arrival_ms, horizon);
    let decision = record.start_ms.unwrap_or(record.end_ms);
    let left = percentage(decision, horizon);
    let mut marks = String::new();
    if decision > record.arrival_ms {
        let width = percentage(decision - record.arrival_ms, horizon);
        marks.push_str(&format!(
            r#"<i class="hatch" style="left:{arrival}%;width:{width}%"></i>"#
        ));
    }
    let description = if let Some(start) = record.start_ms {
        let width = percentage(record.duration_ms, horizon);
        marks.push_str(&format!(
            r#"<i class="service" style="left:{left}%;width:{width}%"></i>"#
        ));
        format!(
            "started at {}, completed at {}",
            millis(start),
            millis(record.end_ms)
        )
    } else {
        marks.push_str(&format!(r#"<b class="cross" style="left:{left}%">×</b>"#));
        format!("{} at {}", record.outcome.as_str(), millis(record.end_ms))
    };
    format!(
        r#"<div class="lane {class}" role="img" title="{name} · {description}" aria-label="{name} · {description}">{marks}</div>"#
    )
}

fn ledger(c: &Comparison) -> String {
    let sample = c
        .immediate
        .records
        .iter()
        .zip(&c.queued.records)
        .take(LEDGER_LIMIT);
    let mut rows = String::new();
    for (a, b) in sample.clone() {
        rows.push_str(&format!(
            "<tr><th scope=\"row\">{}</th><td>{}</td><td>{}</td><td>{}</td>{}{}</tr>",
            escape(&a.id),
            grouped(a.arrival_ms),
            grouped(a.tokens),
            grouped(a.duration_ms),
            decision_cell(a),
            decision_cell(b),
        ));
    }
    format!(
        r#"<section id="ledger" class="panel">
<h2>Request ledger</h2>
<p class="note">Requests shown · {} of {} in arrival order. Times in milliseconds show start → end or the rejection time. Labels show earlier queued work and any resource limits encountered at the front of the queue.</p>
<div class="scroll" role="region" aria-label="Request records" tabindex="0">
<table aria-label="Admission decisions">
<thead><tr><th scope="col">Request</th><th scope="col">Arrival</th><th scope="col">Tokens</th><th scope="col">Duration</th><th scope="col">Immediate</th><th scope="col">FIFO queue</th></tr></thead>
<tbody>{rows}</tbody></table>
</div>
<p class="note">Immediate rejects work when capacity is unavailable. FIFO holds requests in order up to the wait limit, so a large request can delay smaller requests. Oversized requests exceed the full token budget.</p>
</section>"#,
        sample.count(),
        grouped(c.immediate.summary.total),
    )
}

fn decision_cell(record: &Record) -> String {
    let outcome = record.outcome.as_str();
    let end = grouped(record.end_ms);
    let detail = match record.start_ms {
        Some(start) => format!("{} → {end}", grouped(start)),
        None => end,
    };
    let b = record.blockers;
    let reasons = [
        (b.tpm, "Tokens/min"),
        (b.rpm, "Requests/min"),
        (b.concurrency, "Concurrency"),
        (b.fifo, "Earlier queued work"),
    ]
    .into_iter()
    .filter_map(|(blocked, label)| blocked.then_some(label))
    .collect::<Vec<_>>()
    .join(" · ");
    format!(
        r#"<td><b class="{outcome}">{outcome}</b><small>{detail}</small><small>{reasons}</small></td>"#
    )
}

fn escape(id: &str) -> String {
    id.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn grouped(n: impl std::fmt::Display) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (index, digit) in digits.char_indices() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn millis(n: u64) -> String {
    format!("{} ms", grouped(n))
}

fn optional_time(value: Option<u64>) -> String {
    value.map_or_else(|| "—".to_owned(), millis)
}

fn percentage(value: u64, total: u64) -> String {
    format!("{:.6}", 100.0 * value as f64 / total.max(1) as f64)
}

const STYLE: &str = r#"
:root{--ink:#172b40;--sub:#536578;--rule:#dde4e8;--paper:#fff;--mint:#096f65;--violet:#5954ba;--red:#ae4034}
*{box-sizing:border-box}
body{margin:0;color:var(--ink);background:#f4f7f8;font:15px/1.5 system-ui,sans-serif;font-variant-numeric:tabular-nums}
.wrap{width:min(1060px,92%);margin:auto}
header{background:var(--paper);border-bottom:1px solid var(--rule)}
.mast,.brand,nav,.legend,.score,.counts,.span,.axis div{display:flex;align-items:center;gap:12px;flex-wrap:wrap}
.mast,.span,.axis div{justify-content:space-between}
.mast{padding:16px 0}
.brand{font-size:21px;font-weight:750;letter-spacing:-.8px;gap:9px}
nav{gap:20px}a{color:var(--sub);font-size:14px;font-weight:600;text-underline-offset:4px}
a:hover{color:var(--mint)}
h1,h2,p,dl,dd{margin:0}
h1{margin-top:32px;font-size:clamp(30px,5vw,44px);line-height:1.2;letter-spacing:-.05em}
h2{font-size:21px;letter-spacing:-.025em}
.intro,.note,footer,.span,.counts,dt,.score span{color:var(--sub)}
.intro{margin:6px 0 22px}
.limits,.policies,.stats{display:grid;gap:18px;grid-template-columns:repeat(2,minmax(0,1fr))}
.limits{grid-template-columns:repeat(4,minmax(0,1fr));background:var(--ink);border-radius:14px;color:white;padding:18px 24px;margin-bottom:18px}
.limits dt{color:#bfd2e6}
dt,.span,.counts,.note,footer,.legend,.axis{font-size:13px}
dd{font-size:18px;font-weight:650;overflow-wrap:anywhere}
.limits dd{font-size:21px}
.card,.panel{border:1px solid var(--rule);border-radius:16px;background:var(--paper);padding:22px 26px;min-width:0}
.immediate{--accent:var(--violet)}.fifo{--accent:var(--mint)}
.dot{display:inline-block;height:10px;width:10px;border-radius:3px;background:var(--accent);margin-right:9px;vertical-align:1px}
.score{align-items:baseline;margin-top:14px;gap:6px 14px}
.score strong{color:var(--accent);font-size:clamp(36px,5vw,54px);line-height:1.1;letter-spacing:-.045em}
.track{height:9px;background:#e8edf1;border-radius:6px;overflow:hidden;margin:14px 0}
.track i{display:block;height:100%;background:var(--accent)}
.counts{gap:6px 20px}
.counts b,.span b{color:var(--ink)}
.stats,.span{padding-top:14px;margin-top:14px;border-top:1px solid var(--rule)}
.stats{gap:10px 14px}
.finding{margin:18px 0 8px;padding:13px 18px;background:#e2edef;border-left:4px solid #42737e;border-radius:0 8px 8px 0}
.finding strong{margin-right:4px}
.panel{margin-top:24px}
.panel .note{margin-top:6px}
.legend{gap:8px 22px;margin:18px 0}
.hatch{background:repeating-linear-gradient(-45deg,#8597a7 0 1px,#e1e9ed 1px 4px)}
.legend .hatch{display:inline-block;width:18px;height:10px;margin-right:8px}
.cross{color:var(--red);font-size:18px;line-height:1}
.legend .cross{vertical-align:-1px;margin-right:6px}
.row{display:grid;grid-template-columns:clamp(74px,19%,180px) 1fr;gap:12px;padding-right:8px;border-bottom:1px solid var(--rule);align-items:center}
.axis{color:var(--sub);padding-bottom:8px}
.label{font:13px ui-monospace,monospace;overflow:hidden;white-space:nowrap;text-overflow:ellipsis}
.plot{padding:8px 0;border-inline:1px solid var(--rule);background:linear-gradient(to right,transparent calc(100% - 1px),#e5ebef 0) 0 0/25% 100%}
.lane{height:10px;position:relative}
.lane+.lane{margin-top:6px}
.lane i{position:absolute;height:100%;min-width:2px}
.service{background:var(--accent);border-radius:2px}
.lane .cross{position:absolute;top:50%;transform:translate(-50%,-50%)}
.scroll{overflow-x:auto;margin:18px 0}
table{border-collapse:collapse;width:100%;text-align:right;font-size:14px}
th,td{padding:10px;border-bottom:1px solid var(--rule);white-space:nowrap}
thead{background:#f4f7f8;color:var(--sub)}
th:first-child{text-align:left}
tbody th{font:13px ui-monospace,monospace;white-space:normal;overflow-wrap:anywhere;max-width:220px}
td b{font-size:13px;color:var(--red)}
td:has(b){white-space:normal;max-width:200px}
td b.completed{color:var(--mint)}
small{display:block;color:var(--sub);font-size:12px}
footer{padding:24px 0 36px;text-align:center}
@media(max-width:760px){
.policies{grid-template-columns:1fr}
.limits{grid-template-columns:repeat(2,minmax(0,1fr))}
.card,.panel,.limits{padding:18px}
.legend{gap:8px 12px}
}
@media(max-width:430px){.brand{font-size:18px}.brand svg{width:27px}nav{gap:12px}nav a{font-size:12px}.axis{font-size:11px}}
@media print{
*{print-color-adjust:exact}body{background:white}nav{display:none}.wrap{width:100%}
.policies{grid-template-columns:repeat(2,minmax(0,1fr))}
.limits{grid-template-columns:repeat(4,minmax(0,1fr))}
.card,.limits,.row,tr{break-inside:avoid}
.scroll{overflow:visible}th,td{padding:4px;white-space:normal}table{font-size:11px}
}
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{compare, Limits, Request};

    #[test]
    fn bounded_preview_handles_zero_horizon_and_untrusted_labels() {
        let limits = Limits::default();
        let rows: Vec<_> = (0..=LEDGER_LIMIT)
            .map(|i| Request {
                id: format!("query-{i}"),
                arrival_ms: 0,
                tokens: limits.tpm + 1,
                duration_ms: 1,
            })
            .collect();
        let mut c = compare(&rows, limits).unwrap();
        // Public callers may edit records after the parser validates IDs.
        c.immediate.records[0].id = r#"<b title="A&B">"#.into();
        let page = html(&c);
        assert!(page.contains("&lt;b title=&quot;A&amp;B&quot;&gt;"));
        assert!(page.contains("All decisions at 0 ms"));
        assert!(page.contains("no completed requests"));
        assert!(!page.contains("NaN"));
        assert_eq!(page.matches(r#"class="plot""#).count(), PLOT_LIMIT);
        assert_eq!(page.matches(r#"scope="row""#).count(), LEDGER_LIMIT);
        assert!(!page.contains("query-100"));
    }
}
