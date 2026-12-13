//! Check the scheduler against a quadratic reference that retains every admission.
use quotascope::{compare, Limits, Outcome, Request};

struct Admission {
    start: u64,
    end: u64,
    tokens: u64,
}

fn earliest_start(history: &[Admission], head_at: u64, tokens: u64, limits: Limits) -> u64 {
    let mut earliest = head_at;

    // At most concurrency - 1 earlier jobs may still be running. The
    // concurrency-th latest finish gives the first possible free slot.
    let mut finishes: Vec<_> = history.iter().map(|a| a.end).collect();
    if finishes.len() >= limits.concurrency {
        let index = finishes.len() - limits.concurrency;
        earliest = earliest.max(*finishes.select_nth_unstable(index).1);
    }

    // The active window must be a suffix of the start-ordered history.
    // The newest admission outside the longest affordable suffix must age out.
    let mut cost = tokens;
    for (count, prior) in (1_u64..).zip(history.iter().rev()) {
        cost += prior.tokens;
        if cost > limits.tpm || count >= limits.rpm {
            earliest = earliest.max(prior.start + 60_000);
            break;
        }
    }
    earliest
}

#[test]
fn seeded_traces_match_full_history_oracle() {
    // Fixed seed and integer arithmetic make failures reproducible across hosts.
    let mut seed = 0x0123_4567_89ab_cdef_u64;
    let mut draw = |bound: u64| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        (seed >> 32) % bound
    };
    for case in 0..256 {
        let limits = Limits {
            tpm: 5 + draw(60),
            rpm: 1 + draw(12),
            concurrency: 1 + draw(6) as usize,
            max_wait_ms: [0, 1, 59_999, 60_000, 60_001, draw(150_000)][case % 6],
        };
        let mut arrival_ms = 0;
        let trace: Vec<_> = (0..48)
            .map(|i| {
                arrival_ms += [0, 0, 1, 59_999, 60_000, draw(15_000)][draw(6) as usize];
                Request {
                    id: format!("r{i}"),
                    arrival_ms,
                    tokens: 1 + draw(24),
                    duration_ms: [1, 60_000, 1 + draw(150_000)][draw(3) as usize],
                }
            })
            .collect();
        let result = compare(&trace, limits).unwrap();
        for (queued, run) in [(false, result.immediate), (true, result.queued)] {
            let mut history = Vec::new();
            let mut gate = 0;
            assert_eq!(run.records.len(), trace.len());
            for (request, actual) in trace.iter().zip(run.records) {
                let arrival = request.arrival_ms;
                let deadline = arrival + if queued { limits.max_wait_ms } else { 0 };
                let expected = if request.tokens > limits.tpm {
                    // Impossible requests never hold up the FIFO.
                    (Outcome::Oversized, None, arrival)
                } else {
                    let start = earliest_start(&history, arrival.max(gate), request.tokens, limits);
                    gate = start.min(deadline);
                    if start <= deadline {
                        let end = start + request.duration_ms;
                        history.push(Admission {
                            start,
                            end,
                            tokens: request.tokens,
                        });
                        (Outcome::Completed, Some(start), end)
                    } else if queued {
                        (Outcome::Expired, None, deadline)
                    } else {
                        (Outcome::Throttled, None, arrival)
                    }
                };
                assert_eq!(actual.id, request.id);
                assert_eq!(
                    (actual.outcome, actual.start_ms, actual.end_ms),
                    expected,
                    "case {case}, queued={queued}, request {}",
                    request.id
                );
            }
        }
    }
}
