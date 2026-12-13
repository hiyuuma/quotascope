"""Build the Rust CLI and independently check its synthetic experiments. Python 3.9+."""

import csv
import hashlib
import json
import os
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "artifacts"
BIN = ROOT / "target/release" / ("quotascope.exe" if os.name == "nt" else "quotascope")
BUDGETS = (0, 2000, 5000, 15000, 30000, 55000, 57999, 58000, 60000, 120000)


def require(condition, message):
    if not condition:
        raise ValueError(message)


def cli(trace, fmt, *options):
    return subprocess.check_output(
        [BIN, trace, "--format", fmt, *map(str, options)], cwd=ROOT
    )


def verify_run(run, limits):
    rows, summary = run["records"], run["summary"]
    require(len(rows) == summary["total"], "record count mismatch")
    for outcome in ("completed", "expired", "oversized", "throttled"):
        count = sum(row["outcome"] == outcome for row in rows)
        require(count == summary[outcome], f"wrong {outcome} count")

    # Independently audit every admission, including ties in original order.
    admitted = []
    for row in rows:
        start = row["start_ms"]
        if start is None:
            require(row["outcome"] != "completed", "completed without a start")
            continue
        require(row["outcome"] == "completed", "start without completion")
        require(0 <= start - row["arrival_ms"] <= limits["max_wait_ms"], "wait")
        require(row["end_ms"] == start + row["duration_ms"], "duration")
        active = [a for a in admitted if a["start_ms"] > start - 60000]
        require(len(active) < limits["rpm"], "RPM violated")
        cost = sum(a["tokens"] for a in active) + row["tokens"]
        require(cost <= limits["tpm"], "TPM violated")
        running = sum(a["end_ms"] > start for a in admitted)
        require(running < limits["concurrency"], "concurrency violated")
        admitted.append(row)
    require(sum(a["tokens"] for a in admitted) == summary["admitted_tokens"], "token total")
    for field, metric in (("start_ms", "p95_wait_ms"), ("end_ms", "p95_latency_ms")):
        samples = sorted(a[field] - a["arrival_ms"] for a in admitted)
        p95 = samples[len(samples) - 1 - len(samples) // 20] if samples else None
        require(p95 == summary[metric], f"wrong {metric}")


def experiment(name, expected):
    trace = ROOT / "examples" / f"{name}.csv"
    raw = cli(trace, "json")
    require(cli(trace, "json") == raw, "non-deterministic replay")
    replay = json.loads(raw)
    require(replay["schema_version"] == 1, "unexpected JSON schema")
    for policy in ("immediate", "queued"):
        verify_run(replay[policy], replay["limits"])
    before, after = [replay[key]["summary"] for key in ("immediate", "queued")]
    observed = (before["completed"], after["completed"], after["p95_latency_ms"])
    require(observed == expected, f"{name} expected {expected}, got {observed}")
    (OUT / f"{name}.json").write_bytes(raw)
    (OUT / f"{name}.html").write_bytes(cli(trace, "html"))
    return {
        "trace_sha256": hashlib.sha256(trace.read_bytes()).hexdigest(),
        "json_sha256": hashlib.sha256(raw).hexdigest(),
        "limits": replay["limits"],
        "immediate": before,
        "queued": after,
    }


def sweep():
    trace = ROOT / "examples/burst.csv"
    rows = []
    for budget in BUDGETS:
        data = json.loads(cli(trace, "summary", "--max-wait-ms", budget))
        require(data["limits"]["max_wait_ms"] == budget, "ignored budget")
        s = data["queued"]["summary"]
        rows.append((budget, s["completed"], s["expired"], s["p95_wait_ms"],
                     s["p95_latency_ms"], s["admitted_tokens"]))
    require(rows[0][1] == 6 and rows[6][1] == 11 and rows[7][1] == 12,
            "unexpected admission boundary")
    with (OUT / "sweep.csv").open("w", encoding="utf-8", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(("max_wait_ms", "completed", "expired", "p95_wait_ms",
                         "p95_latency_ms", "admitted_tokens"))
        writer.writerows(rows)


def revision():
    if not (ROOT / ".git").exists():
        return None
    try:
        return subprocess.check_output(
            ["git", "rev-parse", "HEAD"], cwd=ROOT, stderr=subprocess.DEVNULL, text=True
        ).strip()
    except (FileNotFoundError, subprocess.CalledProcessError):
        return None


def main():
    OUT.mkdir(exist_ok=True)
    # A failed run must never leave a stale PASS marker.
    marker = OUT / "evidence.json"
    marker.unlink(missing_ok=True)
    for args in (["test"], ["build", "--release"]):
        subprocess.run(
            ["cargo", *args, "--offline", "--locked", "--target-dir", "target"],
            cwd=ROOT, check=True,
        )
    report = {
        "status": "PASS",
        "revision": revision(),
        "rustc": subprocess.check_output(["rustc", "-V"], cwd=ROOT, text=True).strip(),
        "burst": experiment("burst", (6, 12, 60800)),
        "head-of-line": experiment("head-of-line", (5, 2, 60000)),
    }
    sweep()
    marker.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print("PASS | two fixtures, ten wait budgets | artifacts/evidence.json")


if __name__ == "__main__":
    main()
