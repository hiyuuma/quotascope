//! Replay one synthetic request stream against two shared-quota policies.
//!
//! ```
//! use quotascope::{compare, parse_trace, Limits};
//! let input = parse_trace("id,arrival_ms,tokens,duration_ms\na,0,8,10\nb,0,4,10\n")?;
//! let limits = Limits { tpm: 10, rpm: 10, concurrency: 2, max_wait_ms: 60_000 };
//! let result = compare(&input, limits)?;
//! assert_eq!(result.immediate.summary.throttled, 1);
//! assert_eq!(result.queued.records[1].start_ms, Some(60_000));
//! # Ok::<(), String>(())
//! ```
mod engine;
mod input;
pub mod report;

pub use engine::compare;
pub use input::{parse_trace, MAX_INPUT_BYTES};

/// A single reservation. Tokens are charged in full at start, with no refunds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub id: String,
    pub arrival_ms: u64,
    pub tokens: u64,
    pub duration_ms: u64,
}

/// One quota pool shared by all requests. The wait budget only applies to FIFO.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub tpm: u64,
    pub rpm: u64,
    pub concurrency: usize,
    pub max_wait_ms: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            tpm: 10_000,
            rpm: 6,
            concurrency: 2,
            max_wait_ms: 60_000,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Completed,
    Throttled,
    Expired,
    Oversized,
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Throttled => "throttled",
            Self::Expired => "expired",
            Self::Oversized => "oversized",
        }
    }
}

/// Causes seen before the final decision. FIFO means earlier work held the queue.
/// Resource limits are evaluated when the request reaches the head.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Blockers {
    pub tpm: bool,
    pub rpm: bool,
    pub concurrency: bool,
    pub fifo: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub id: String,
    pub arrival_ms: u64,
    pub tokens: u64,
    pub duration_ms: u64,
    pub start_ms: Option<u64>,
    /// Completion time for admitted work, decision time for other outcomes.
    pub end_ms: u64,
    pub outcome: Outcome,
    pub blockers: Blockers,
}

/// Percentiles use nearest rank over completed requests only.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub total: usize,
    pub completed: usize,
    pub throttled: usize,
    pub expired: usize,
    pub oversized: usize,
    pub peak_in_flight: usize,
    pub admitted_tokens: u64,
    pub p95_wait_ms: Option<u64>,
    pub p95_latency_ms: Option<u64>,
    /// Last terminal event relative to the trace origin, including failures.
    pub makespan_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub summary: Summary,
    pub records: Vec<Record>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comparison {
    pub limits: Limits,
    pub immediate: Run,
    pub queued: Run,
}
