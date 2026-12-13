use crate::{input, Blockers, Comparison, Limits, Outcome, Record, Request, Run, Summary};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, VecDeque};

pub(crate) const WINDOW_MS: u64 = 60_000;

/// Compare admission policies on an ordered, nonempty trace in a single quota pool.
/// Returns an error on invalid input or if a time or token aggregate would overflow.
pub fn compare(rows: &[Request], limits: Limits) -> Result<Comparison, String> {
    input::validate_rows(rows)?;
    input::validate_limits(rows, limits)?;
    Ok(Comparison {
        limits,
        immediate: replay(rows, limits, Policy::Immediate)?,
        queued: replay(rows, limits, Policy::Fifo)?,
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Policy {
    Immediate,
    Fifo,
}

#[derive(Default)]
struct Ledger {
    // Admissions are time-ordered, but jobs may finish out of order.
    reservations: VecDeque<(u64, u64)>,
    finishes: BinaryHeap<Reverse<u64>>,
    used: u64,
}

impl Ledger {
    fn advance(&mut self, now: u64) {
        while self
            .reservations
            .front()
            .is_some_and(|&(until, _)| until <= now)
        {
            self.used -= self.reservations.pop_front().unwrap().1;
        }
        while self.finishes.peek().is_some_and(|&Reverse(end)| end <= now) {
            self.finishes.pop();
        }
    }

    fn blocked(&self, tokens: u64, limits: Limits) -> Blockers {
        Blockers {
            tpm: tokens > limits.tpm - self.used,
            rpm: self.reservations.len() as u64 >= limits.rpm,
            concurrency: self.finishes.len() >= limits.concurrency,
            fifo: false,
        }
    }

    fn next_change(&self, blocked: Blockers) -> u64 {
        // Each binding constraint must clear. Recheck after the later event:
        // a single reservation expiry may not free enough tokens.
        let mut next = 0;
        if blocked.tpm || blocked.rpm {
            next = self.reservations.front().expect("quota in use").0;
        }
        if blocked.concurrency {
            next = next.max(self.finishes.peek().expect("all slots in use").0);
        }
        next
    }

    fn admit(&mut self, now: u64, row: &Request) {
        self.used += row.tokens;
        self.reservations.push_back((now + WINDOW_MS, row.tokens));
        self.finishes.push(Reverse(now + row.duration_ms));
    }
}

fn replay(rows: &[Request], limits: Limits, policy: Policy) -> Result<Run, String> {
    let mut ledger = Ledger::default();
    let mut records = Vec::with_capacity(rows.len());
    let mut summary = Summary {
        total: rows.len(),
        ..Default::default()
    };
    let mut waits = Vec::with_capacity(rows.len());
    let mut latencies = Vec::with_capacity(rows.len());
    let mut now = 0;

    for row in rows {
        // Deadlines are ordered because all jobs have the same wait budget.
        // Thus the next FIFO head cannot expire before this one is decided.
        let deadline = row.arrival_ms + limits.max_wait_ms;
        let mut blockers = Blockers::default();
        let (outcome, start, end) = if row.tokens > limits.tpm {
            summary.oversized += 1;
            blockers.tpm = true;
            (Outcome::Oversized, None, row.arrival_ms)
        } else {
            blockers.fifo = now > row.arrival_ms;
            now = now.max(row.arrival_ms);
            loop {
                ledger.advance(now);
                let blocked = ledger.blocked(row.tokens, limits);
                // Keep queue delay distinct from limits encountered at the head.
                blockers.tpm |= blocked.tpm;
                blockers.rpm |= blocked.rpm;
                blockers.concurrency |= blocked.concurrency;
                if blocked == Blockers::default() {
                    ledger.admit(now, row);
                    let end = now + row.duration_ms;
                    summary.completed += 1;
                    summary.admitted_tokens = summary
                        .admitted_tokens
                        .checked_add(row.tokens)
                        .ok_or("admitted token total overflows u64")?;
                    summary.peak_in_flight = summary.peak_in_flight.max(ledger.finishes.len());
                    waits.push(now - row.arrival_ms);
                    latencies.push(end - row.arrival_ms);
                    break (Outcome::Completed, Some(now), end);
                }
                if policy == Policy::Immediate {
                    summary.throttled += 1;
                    break (Outcome::Throttled, None, now);
                }
                let next = ledger.next_change(blocked);
                if next > deadline {
                    now = deadline;
                    summary.expired += 1;
                    break (Outcome::Expired, None, now);
                }
                now = next;
            }
        };
        summary.makespan_ms = summary.makespan_ms.max(end);
        records.push(Record {
            id: row.id.clone(),
            arrival_ms: row.arrival_ms,
            tokens: row.tokens,
            duration_ms: row.duration_ms,
            start_ms: start,
            end_ms: end,
            outcome,
            blockers,
        });
    }
    summary.p95_wait_ms = p95(&mut waits);
    summary.p95_latency_ms = p95(&mut latencies);
    Ok(Run { summary, records })
}

fn p95(samples: &mut [u64]) -> Option<u64> {
    if samples.is_empty() {
        return None;
    }
    let rank = (95 * samples.len()).div_ceil(100);
    Some(*samples.select_nth_unstable(rank - 1).1)
}
