#!/usr/bin/env python3
"""Reproducible equal-limit Django vs Rust benchmark (Sprint 03.4).

Measures on identical 100k-product DB copies (separate disposable containers, equal CPU/RAM limits):
  - Cold first-request latency & warm steady-state p50/p95/p99, RPS, errors
  - Alternating server order across rounds (Django->Rust, Rust->Django, Django->Rust)
  - Container CPU/RAM snapshot (`docker stats --no-stream`)
  - pg_stat_database delta per request
  - Playwright browser search click-to-result latency (exact SKU + partial text)
  - Strict result-count equality between Django and Rust
Saves raw per-request JSON to --out.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import json
import os
import statistics
import subprocess
import time
import urllib.parse
import urllib.request
from pathlib import Path

from playwright.sync_api import sync_playwright

CHROME_PATH = r"C:\Program Files\Google\Chrome\Application\chrome.exe"


def _load_env(path: Path) -> dict[str, str]:
    out: dict[str, str] = {}
    if path.exists():
        for raw in path.read_text(encoding="utf-8").splitlines():
            line = raw.strip()
            if line and not line.startswith("#") and "=" in line:
                k, v = line.split("=", 1)
                out[k.strip()] = v.strip().strip('"').strip("'")
    return out


def _req(url: str, token: str | None = None, body: dict | None = None) -> tuple[int, float, dict]:
    headers = {"Accept": "application/json"}
    data = None
    if body is not None:
        headers["Content-Type"] = "application/json"
        data = json.dumps(body).encode("utf-8")
    if token:
        headers["Authorization"] = f"Bearer {token}"
    req = urllib.request.Request(url, data=data, headers=headers)
    t0 = time.perf_counter()
    try:
        with urllib.request.urlopen(req, timeout=30) as resp:
            raw = resp.read().decode("utf-8")
            return resp.status, (time.perf_counter() - t0) * 1000.0, (json.loads(raw) if raw else {})
    except Exception:
        return 500, (time.perf_counter() - t0) * 1000.0, {}


def _pct(sorted_vals: list[float], p: float) -> float:
    if not sorted_vals:
        return 0.0
    idx = min(len(sorted_vals) - 1, max(0, int(round((p / 100.0) * (len(sorted_vals) - 1)))))
    return round(sorted_vals[idx], 2)


def _pg_stats(db_container: str, db_name: str) -> dict[str, int]:
    sql = f"SELECT xact_commit, blks_hit, tup_returned FROM pg_stat_database WHERE datname='{db_name}';"
    out = subprocess.check_output(
        ["docker", "exec", db_container, "psql", "-U", "mise", "-d", db_name, "-t", "-A", "-c", sql],
        text=True,
    ).strip()
    xc, bh, tr = [int(x) for x in out.split("|")]
    return {"xact_commit": xc, "blks_hit": bh, "tup_returned": tr}


def _docker_stats(container: str) -> dict[str, str]:
    out = subprocess.check_output(
        ["docker", "stats", "--no-stream", "--format", "{{.CPUPerc}}|{{.MemUsage}}", container],
        text=True,
    ).strip()
    cpu, mem = out.split("|")
    return {"cpu": cpu, "mem": mem}


def _run_scenario(
    base_url: str,
    path: str,
    token: str,
    total_requests: int,
    concurrency: int,
    warmup: int,
    db_container: str,
    db_name: str,
) -> dict:
    url = f"{base_url.rstrip('/')}{path}"
    # Cold first sample (before warmup on first call)
    cold_code, cold_ms, cold_body = _req(url, token=token)
    for _ in range(warmup):
        _req(url, token=token)

    before = _pg_stats(db_container, db_name)
    t_start = time.perf_counter()
    results: list[tuple[int, float]] = []
    with concurrent.futures.ThreadPoolExecutor(max_workers=concurrency) as ex:
        futs = [ex.submit(_req, url, token) for _ in range(total_requests)]
        for f in concurrent.futures.as_completed(futs):
            code, ms, _ = f.result()
            results.append((code, ms))
    wall_s = time.perf_counter() - t_start
    after = _pg_stats(db_container, db_name)

    lats = sorted(ms for _, ms in results)
    errs = sum(1 for c, _ in results if c >= 400 or c == 0)
    return {
        "cold_first_ms": round(cold_ms, 2),
        "cold_code": cold_code,
        "result_count": cold_body.get("count") if isinstance(cold_body, dict) else None,
        "n": total_requests,
        "concurrency": concurrency,
        "wall_s": round(wall_s, 3),
        "rps": round(total_requests / max(wall_s, 0.001), 2),
        "errors": errs,
        "error_rate_pct": round((errs / total_requests) * 100.0, 2),
        "p50_ms": _pct(lats, 50),
        "p95_ms": _pct(lats, 95),
        "p99_ms": _pct(lats, 99),
        "mean_ms": round(statistics.mean(lats), 2),
        "pg_delta_per_req": {
            k: round((after[k] - before[k]) / max(total_requests, 1), 2)
            for k in ("xact_commit", "blks_hit", "tup_returned")
        },
        "raw_latencies_ms": [round(x, 2) for x in lats],
    }


def _browser_search_ms(base_url: str, owner_pw: str, query: str, expect_testid: str | None = None, runs: int = 3) -> dict:
    samples: list[float] = []
    with sync_playwright() as p:
        kw: dict = {"headless": True}
        if Path(CHROME_PATH).exists():
            kw["executable_path"] = CHROME_PATH
        b = p.chromium.launch(**kw)
        ctx = b.new_context(viewport={"width": 1440, "height": 900})
        page = ctx.new_page()
        page.goto(f"{base_url}/login", wait_until="networkidle")
        page.get_by_test_id("login-email").fill("owner@mise.az")
        page.get_by_test_id("login-password").fill(owner_pw)
        page.get_by_test_id("login-submit").click()
        page.get_by_test_id("dash-products-count").wait_for(state="visible", timeout=20000)
        comp_sel = page.get_by_test_id("company-selector")
        for idx, txt in enumerate(comp_sel.locator("option").all_inner_texts()):
            if "Retail" in txt:
                val = comp_sel.locator("option").nth(idx).get_attribute("value")
                if val:
                    comp_sel.select_option(val)
                break
        page.wait_for_timeout(400)
        page.get_by_test_id("nav-catalog-products").click()
        page.get_by_test_id("products-table").wait_for(state="visible", timeout=20000)
        for _ in range(runs):
            page.get_by_test_id("catalog-search").fill("")
            page.get_by_test_id("catalog-search").press("Enter")
            page.wait_for_timeout(250)
            t0 = time.perf_counter()
            page.get_by_test_id("catalog-search").fill(query)
            page.get_by_test_id("catalog-search").press("Enter")
            if expect_testid:
                page.get_by_test_id(expect_testid).wait_for(state="visible", timeout=20000)
            else:
                page.locator("tbody tr").first.wait_for(state="visible", timeout=20000)
            samples.append(round((time.perf_counter() - t0) * 1000.0, 2))
        b.close()
    samples_sorted = sorted(samples)
    return {"samples_ms": samples, "median_ms": round(statistics.median(samples_sorted), 2)}


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--django-api", default="http://127.0.0.1:8011")
    parser.add_argument("--rust-api", default="http://127.0.0.1:8111")
    parser.add_argument("--django-ui", default="")
    parser.add_argument("--rust-ui", default="")
    parser.add_argument("--django-container", default="mise-bench-dj")
    parser.add_argument("--rust-container", default="mise-bench-rs")
    parser.add_argument("--db-container", default="mise-rust-mise-rust-db-1")
    parser.add_argument("--db-name", default="mise_bench_s034")
    parser.add_argument("--requests", type=int, default=120)
    parser.add_argument("--concurrency", type=int, default=6)
    parser.add_argument("--warmup", type=int, default=10)
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument("--browser-only", action="store_true")
    parser.add_argument("--out", default="docs/design-review/sprint03-4/bench_100k_raw.json")
    args = parser.parse_args()

    repo_root = Path(__file__).resolve().parent.parent
    env_vals = {**_load_env(repo_root / ".env"), **os.environ}
    owner_pw = env_vals["MISE_DEMO_OWNER_PASSWORD"]

    report: dict = {"config": vars(args), "rounds": [], "docker_stats": {}, "browser_click_to_result_ms": {}}
    out_path = Path(args.out)
    if not out_path.is_absolute():
        out_path = repo_root / out_path
    out_path.parent.mkdir(parents=True, exist_ok=True)

    try:
        if not args.browser_only:
            tokens: dict[str, str] = {}
            ctx_map: dict[str, dict] = {}
            for name, url in [("django", args.django_api), ("rust", args.rust_api)]:
                _, _, auth = _req(f"{url}/api/v1/auth/login/", body={"email": "owner@mise.az", "password": owner_pw})
                tokens[name] = auth["access"]
                _, _, ctx = _req(f"{url}/api/v1/tenancy/context/", token=tokens[name])
                ctx_map[name] = ctx

            def comp_branch(name: str) -> tuple[str, str]:
                c = next(x for x in ctx_map[name]["companies"] if x["code"] == "MISE-RET")["id"]
                b = next(x for x in ctx_map[name]["branches"] if x["code"] == "RET-MAIN")["id"]
                return c, b

            scenarios = [
                ("products_list", lambda c, b: f"/api/v1/catalog/products/?company_id={c}&branch_id={b}&page_size=20"),
                ("search_exact_sku", lambda c, b: f"/api/v1/catalog/products/?company_id={c}&branch_id={b}&search=BENCH-050000"),
                ("search_exact_barcode", lambda c, b: f"/api/v1/catalog/products/?company_id={c}&branch_id={b}&search=9900000050000"),
                ("search_partial_utf8", lambda c, b: f"/api/v1/catalog/products/?company_id={c}&branch_id={b}&search=" + urllib.parse.quote("Şəhər 42")),
                ("search_multi_100", lambda c, b: f"/api/v1/catalog/products/?company_id={c}&branch_id={b}&search=BENCH-0500"),
                ("search_empty", lambda c, b: f"/api/v1/catalog/products/?company_id={c}&branch_id={b}&search=ZZZ-NO-MATCH-9999"),
                ("dashboard_summary", lambda c, b: f"/api/v1/dashboard/summary/?branch_id={b}"),
            ]

            for r_idx in range(args.rounds):
                order = ["django", "rust"] if r_idx % 2 == 0 else ["rust", "django"]
                round_data: dict = {"round": r_idx + 1, "order": order, "results": {}}
                for s_name, path_fn in scenarios:
                    round_data["results"][s_name] = {}
                    for srv in order:
                        url = args.django_api if srv == "django" else args.rust_api
                        cid, bid = comp_branch(srv)
                        res = _run_scenario(
                            url,
                            path_fn(cid, bid),
                            tokens[srv],
                            args.requests,
                            args.concurrency,
                            args.warmup,
                            args.db_container,
                            args.db_name,
                        )
                        round_data["results"][s_name][srv] = res
                        print(
                            f"[R{r_idx+1}] {s_name:22s} {srv:6s} "
                            f"cnt={res['result_count']} p50={res['p50_ms']} p95={res['p95_ms']} p99={res['p99_ms']} "
                            f"rps={res['rps']} err={res['error_rate_pct']}%",
                            flush=True,
                        )
                    dj_cnt = round_data["results"][s_name]["django"]["result_count"]
                    rs_cnt = round_data["results"][s_name]["rust"]["result_count"]
                    if dj_cnt is not None and rs_cnt is not None:
                        assert dj_cnt == rs_cnt, f"Count mismatch on {s_name}: django={dj_cnt} rust={rs_cnt}"
                report["rounds"].append(round_data)

        for srv, cname in [("django", args.django_container), ("rust", args.rust_container)]:
            try:
                report["docker_stats"][srv] = _docker_stats(cname)
            except Exception as exc:
                report["docker_stats"][srv] = {"error": str(exc)}

        if args.django_ui and args.rust_ui:
            report["browser_click_to_result_ms"]["django_exact_sku"] = _browser_search_ms(
                args.django_ui, owner_pw, "BENCH-050000", "prod-row-BENCH-050000"
            )
            report["browser_click_to_result_ms"]["rust_exact_sku"] = _browser_search_ms(
                args.rust_ui, owner_pw, "BENCH-050000", "prod-row-BENCH-050000"
            )
            report["browser_click_to_result_ms"]["django_exact_barcode"] = _browser_search_ms(
                args.django_ui, owner_pw, "9900000050000", "prod-row-BENCH-050000"
            )
            report["browser_click_to_result_ms"]["rust_exact_barcode"] = _browser_search_ms(
                args.rust_ui, owner_pw, "9900000050000", "prod-row-BENCH-050000"
            )
            print("Browser click-to-result:", json.dumps(report["browser_click_to_result_ms"]), flush=True)
    finally:
        out_path.write_text(json.dumps(report, indent=2, ensure_ascii=False), encoding="utf-8")
        print(f"\nSaved raw benchmark results to {out_path}", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
