#!/usr/bin/env python3
"""Benchmark harness comparing Django vs Rust HTTP endpoints under equal limits.

Measures p50/p95/p99 latency (ms), throughput (req/s), error rate, and optional Docker stats.
Usage:
    python scripts/bench_django_vs_rust.py --django http://127.0.0.1:8000 --rust http://127.0.0.1:8100 --label demo
"""

from __future__ import annotations

import argparse
import concurrent.futures
import json
import math
import os
import subprocess
import time
import urllib.error
import urllib.parse
import urllib.request
from typing import Any


def load_dotenv(path: str = ".env") -> None:
    if not os.path.exists(path):
        return
    with open(path, encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if not line or line.startswith("#") or "=" not in line:
                continue
            k, v = line.split("=", 1)
            os.environ.setdefault(k.strip(), v.strip().strip('"').strip("'"))


def req(base: str, method: str, path: str, token: str, body: dict[str, Any] | None = None) -> tuple[int, float]:
    url = f"{base.rstrip('/')}{path}"
    data = json.dumps(body).encode("utf-8") if body is not None else None
    headers = {"Authorization": f"Bearer {token}", "Accept": "application/json"}
    if body is not None:
        headers["Content-Type"] = "application/json"
    r = urllib.request.Request(url, data=data, headers=headers, method=method)
    t0 = time.perf_counter()
    try:
        with urllib.request.urlopen(r, timeout=30) as resp:
            resp.read()
            return resp.status, (time.perf_counter() - t0) * 1000.0
    except urllib.error.HTTPError as e:
        e.read()
        return e.code, (time.perf_counter() - t0) * 1000.0
    except Exception:
        return 0, (time.perf_counter() - t0) * 1000.0


def login(base: str, email: str, password: str) -> str:
    url = f"{base.rstrip('/')}/api/v1/auth/login/"
    r = urllib.request.Request(
        url, data=json.dumps({"email": email, "password": password}).encode("utf-8"),
        headers={"Content-Type": "application/json"}, method="POST",
    )
    with urllib.request.urlopen(r, timeout=15) as resp:
        return json.loads(resp.read().decode("utf-8"))["access"]


def get_json(base: str, path: str, token: str) -> Any:
    r = urllib.request.Request(f"{base.rstrip('/')}{path}", headers={"Authorization": f"Bearer {token}"})
    with urllib.request.urlopen(r, timeout=15) as resp:
        return json.loads(resp.read().decode("utf-8"))


def pct(vals: list[float], p: float) -> float:
    if not vals:
        return 0.0
    s = sorted(vals)
    idx = max(0, min(len(s) - 1, math.ceil(len(s) * p / 100.0) - 1))
    return round(s[idx], 2)


def docker_mem_cpu(container: str) -> str:
    try:
        out = subprocess.check_output(
            ["docker", "stats", "--no-stream", "--format", "{{.CPUPerc}}|{{.MemUsage}}", container],
            text=True, timeout=10,
        ).strip()
        return out
    except Exception:
        return "n/a"


def bench_scenario(
    name: str, base: str, token: str, path: str, *, concurrency: int, total: int, warmup: int, runs: int
) -> dict[str, Any]:
    for _ in range(warmup):
        req(base, "GET", path, token)

    run_results = []
    for _ in range(runs):
        latencies: list[float] = []
        errors = 0
        t0 = time.perf_counter()
        with concurrent.futures.ThreadPoolExecutor(max_workers=concurrency) as ex:
            futs = [ex.submit(req, base, "GET", path, token) for _ in range(total)]
            for f in futs:
                code, ms = f.result()
                latencies.append(ms)
                if code != 200:
                    errors += 1
        elapsed = time.perf_counter() - t0
        run_results.append({
            "p50": pct(latencies, 50),
            "p95": pct(latencies, 95),
            "p99": pct(latencies, 99),
            "rps": round(total / elapsed, 1) if elapsed > 0 else 0.0,
            "error_rate_pct": round(100.0 * errors / total, 2),
        })
    return {
        "scenario": name,
        "median_p50_ms": pct([r["p50"] for r in run_results], 50),
        "median_p95_ms": pct([r["p95"] for r in run_results], 50),
        "median_p99_ms": pct([r["p99"] for r in run_results], 50),
        "median_rps": pct([r["rps"] for r in run_results], 50),
        "max_error_rate_pct": max(r["error_rate_pct"] for r in run_results),
        "runs": run_results,
    }


def main() -> None:
    load_dotenv()
    p = argparse.ArgumentParser()
    p.add_argument("--django", required=True)
    p.add_argument("--rust", required=True)
    p.add_argument("--django-container", default="")
    p.add_argument("--rust-container", default="")
    p.add_argument("--label", default="demo")
    p.add_argument("--requests", type=int, default=60)
    p.add_argument("--concurrency", type=int, default=8)
    p.add_argument("--warmup", type=int, default=10)
    p.add_argument("--runs", type=int, default=3)
    p.add_argument("--search-term", default="BENCH-0050")
    p.add_argument("--out", default="")
    args = p.parse_args()

    pw = os.environ["MISE_DEMO_OWNER_PASSWORD"]
    report: dict[str, Any] = {"label": args.label, "requests": args.requests, "concurrency": args.concurrency, "runs": args.runs, "targets": {}}

    for target, base, cname in [("django", args.django, args.django_container), ("rust", args.rust, args.rust_container)]:
        tok = login(base, "owner@mise.az", pw)
        ctx = get_json(base, "/api/v1/tenancy/context/", tok)
        b_main = next(b for b in ctx["branches"] if b["code"] == "RET-MAIN")["id"]
        stats_before = docker_mem_cpu(cname) if cname else "n/a"
        scenarios = [
            bench_scenario("products_list", base, tok, f"/api/v1/catalog/products/?branch_id={b_main}&page=1&page_size=20",
                           concurrency=args.concurrency, total=args.requests, warmup=args.warmup, runs=args.runs),
            bench_scenario("products_search", base, tok, f"/api/v1/catalog/products/?branch_id={b_main}&search={urllib.parse.quote(args.search_term)}&page=1&page_size=20",
                           concurrency=args.concurrency, total=args.requests, warmup=args.warmup, runs=args.runs),
            bench_scenario("dashboard_summary", base, tok, f"/api/v1/dashboard/summary/?branch_id={b_main}",
                           concurrency=args.concurrency, total=args.requests, warmup=args.warmup, runs=args.runs),
        ]
        stats_after = docker_mem_cpu(cname) if cname else "n/a"
        report["targets"][target] = {"stats_before": stats_before, "stats_after": stats_after, "scenarios": scenarios}

    print(json.dumps(report, indent=2))
    if args.out:
        with open(args.out, "w", encoding="utf-8") as f:
            json.dump(report, f, indent=2)


if __name__ == "__main__":
    main()
