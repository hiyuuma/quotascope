//! Small counterexamples that pin down policy, validation and summary semantics.
use quotascope::{compare, parse_trace, Blockers, Comparison, Limits, Outcome};

const HEADER: &str = "id,arrival_ms,tokens,duration_ms\n";

fn replay(body: &str, limits: Limits) -> Comparison {
    let rows = parse_trace(&format!("{HEADER}{body}")).unwrap();
    compare(&rows, limits).unwrap()
}

#[test]
fn rpm_expires_exactly_one_minute_after_start() {
    let limits = Limits {
        rpm: 1,
        ..Limits::default()
    };
    let run = replay("a,31,1,1\nb,60030,1,1\nc,60031,1,1", limits).immediate;
    assert_eq!(
        run.records[1].blockers,
        Blockers {
            rpm: true,
            ..Default::default()
        }
    );
    assert_eq!(run.records[2].start_ms, Some(60_031));
}

#[test]
fn tpm_can_require_multiple_expirations_and_allows_an_exact_fit() {
    let limits = Limits {
        tpm: 10,
        ..Limits::default()
    };
    let run = replay("a,0,2,1\nb,20,8,1\nc,30,9,1", limits).queued;
    assert_eq!(run.records[1].start_ms, Some(20));
    assert_eq!(
        run.records[2].blockers,
        Blockers {
            tpm: true,
            ..Default::default()
        }
    );
    assert_eq!(run.records[2].start_ms, Some(60_020));
}

#[test]
fn later_job_can_release_its_slot_first_at_an_inclusive_deadline() {
    let jobs = "first,0,1,100\nsecond,1,1,9\nthird,2,1,1";
    let mut limits = Limits {
        max_wait_ms: 8,
        ..Limits::default()
    };
    let accepted = replay(jobs, limits).queued;
    assert_eq!(accepted.records[2].start_ms, Some(10));
    assert!(accepted.records[2].blockers.concurrency);
    assert_eq!(accepted.summary.peak_in_flight, 2);
    assert_eq!(accepted.summary.makespan_ms, 100);

    limits.max_wait_ms -= 1;
    let rejected = replay(jobs, limits).queued;
    assert_eq!(rejected.records[2].outcome, Outcome::Expired);
    assert_eq!(rejected.records[2].end_ms, 9);
}

#[test]
fn small_job_waits_for_head_expiry_but_oversized_job_is_decided_on_arrival() {
    let limits = Limits {
        tpm: 10,
        max_wait_ms: 100,
        ..Limits::default()
    };
    let result = replay("a,0,8,1\nhead,1,9,1\nhuge,2,11,1\nsmall,3,2,1", limits);
    assert_eq!(result.immediate.records[3].start_ms, Some(3));
    let rows = &result.queued.records;
    assert_eq!(rows[1].outcome, Outcome::Expired);
    assert_eq!(rows[2].outcome, Outcome::Oversized);
    assert_eq!(rows[2].end_ms, 2);
    assert_eq!(
        rows[3].blockers,
        Blockers {
            fifo: true,
            ..Default::default()
        }
    );
    assert_eq!(rows[3].start_ms, Some(101));
}

#[test]
fn no_completion_has_no_percentiles() {
    let result = replay("huge,42,10001,10", Limits::default());
    for run in [result.immediate, result.queued] {
        assert_eq!(run.summary.p95_wait_ms, None);
        assert_eq!(run.summary.p95_latency_ms, None);
        assert_eq!(run.summary.makespan_ms, 42);
        assert_eq!(run.summary.admitted_tokens, 0);
    }
}

#[test]
fn nearest_rank_uses_only_completed_requests() {
    let mut body = String::from("skip,0,10001,1\n");
    for i in 1..=21 {
        body.push_str(&format!("r{i},0,1,10\n"));
    }
    let limits = Limits {
        rpm: 21,
        concurrency: 1,
        ..Limits::default()
    };
    let summary = replay(&body, limits).queued.summary;
    // Rank ceil(21 * .95) = 20, with waits of 0, 10, ... , 200.
    assert_eq!(summary.p95_wait_ms, Some(190));
    assert_eq!(summary.p95_latency_ms, Some(200));
}

#[test]
fn rejects_overflow_even_when_individual_fields_fit() {
    let limits = Limits {
        tpm: u64::MAX,
        ..Limits::default()
    };
    let body = format!("{HEADER}a,0,{},1\nb,60000,1,1", u64::MAX);
    let rows = parse_trace(&body).unwrap();
    assert!(compare(&rows[..1], limits).is_ok());
    assert!(compare(&rows, limits).is_err());
    let latest = parse_trace(&format!("{HEADER}a,{},1,1", u64::MAX)).unwrap();
    assert!(compare(&latest, limits).is_err());
}

#[test]
fn malformed_traces_and_zero_capacity_are_errors() {
    for body in [
        "",
        "a,0,1,1\na,1,1,1",
        "a,2,1,1\nb,1,1,1",
        "<a>,0,1,1",
        "a,0,0,1",
        "a,0,1,0",
        "a,0,1",
        "a,0,1,1,2",
        "a,-1,1,1",
        "a,0,18446744073709551616,1",
    ] {
        assert!(parse_trace(&format!("{HEADER}{body}")).is_err(), "{body:?}");
    }
    let rows = parse_trace(&format!("{HEADER}a,0,1,1")).unwrap();
    let limits = Limits::default();
    for invalid in [
        Limits { tpm: 0, ..limits },
        Limits { rpm: 0, ..limits },
        Limits {
            concurrency: 0,
            ..limits
        },
    ] {
        assert!(compare(&rows, invalid).is_err());
    }
}

#[test]
fn queue_delay_does_not_hide_the_next_resource_limit() {
    let run = replay(
        "a,0,4000,5\nb,0,4000,5\nc,0,3000,5",
        Limits {
            concurrency: 1,
            ..Default::default()
        },
    )
    .queued;
    let last = &run.records[2];
    assert!(last.blockers.fifo && last.blockers.tpm && last.blockers.concurrency);
    assert!(!last.blockers.rpm);
    assert_eq!(last.start_ms, Some(60_000));
}
