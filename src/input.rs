use crate::{Limits, Request};
use std::collections::HashSet;

pub const MAX_INPUT_BYTES: usize = 32 * 1024 * 1024;
const MAX_ROWS: usize = 250_000;
const HEADER: &str = "id,arrival_ms,tokens,duration_ms";

/// Parse a restricted CSV dialect. No quotes, inferred units, reordering or missing fields.
pub fn parse_trace(text: &str) -> Result<Vec<Request>, String> {
    if text.len() > MAX_INPUT_BYTES {
        return Err("trace exceeds 32 MiB".into());
    }
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    if lines.next() != Some(HEADER) {
        return Err(format!("line 1: expected {HEADER}"));
    }
    let mut rows = Vec::new();
    for (index, line) in lines.enumerate() {
        let n = index + 2;
        if index >= MAX_ROWS {
            return Err(format!("at most {MAX_ROWS} requests allowed"));
        }
        let mut fields = line.split(',');
        let id = fields.next().unwrap_or_default().to_owned();
        let mut number = |name: &str| {
            let s = fields.next().unwrap_or_default();
            let error = || format!("line {n}: expected unsigned integer for {name}");
            if !s.bytes().all(|b| b.is_ascii_digit()) {
                return Err(error());
            }
            s.parse::<u64>().map_err(|_| error())
        };
        let arrival_ms = number("arrival_ms")?;
        let tokens = number("tokens")?;
        let duration_ms = number("duration_ms")?;
        if fields.next().is_some() {
            return Err(format!("line {n}: expected four fields"));
        }
        rows.push(Request {
            id,
            arrival_ms,
            tokens,
            duration_ms,
        });
    }
    validate_rows(&rows)?;
    Ok(rows)
}

pub(crate) fn validate_rows(rows: &[Request]) -> Result<(), String> {
    if rows.is_empty() || rows.len() > MAX_ROWS {
        return Err(format!("expected 1 to {MAX_ROWS} requests"));
    }
    let mut ids = HashSet::with_capacity(rows.len());
    let mut last_arrival = 0;
    for (i, row) in rows.iter().enumerate() {
        let n = i + 2;
        if !(1..=64).contains(&row.id.len())
            || !row
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.:-".contains(&b))
        {
            return Err(format!("line {n}: id must match [A-Za-z0-9_.:-]{{1,64}}"));
        }
        if !ids.insert(&row.id) {
            return Err(format!("line {n}: duplicate id"));
        }
        if row.arrival_ms < last_arrival {
            return Err(format!("line {n}: arrival_ms must be nondecreasing"));
        }
        if row.tokens == 0 || row.duration_ms == 0 {
            return Err(format!("line {n}: tokens and duration_ms must be positive"));
        }
        last_arrival = row.arrival_ms;
    }
    Ok(())
}

pub(crate) fn validate_limits(rows: &[Request], limits: Limits) -> Result<(), String> {
    if limits.tpm == 0 || limits.rpm == 0 || limits.concurrency == 0 {
        return Err("tpm, rpm and concurrency must be positive".into());
    }
    // Bound the entire possible timeline before simulation, including quota expiry.
    for (index, row) in rows.iter().enumerate() {
        row.arrival_ms
            .checked_add(limits.max_wait_ms)
            .and_then(|t| t.checked_add(row.duration_ms.max(crate::engine::WINDOW_MS)))
            .ok_or_else(|| format!("line {}: time range overflows u64", index + 2))?;
    }
    Ok(())
}
