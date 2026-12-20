#!/usr/bin/env python3
"""Automated verification suite for Mise Sprint 01 baseline.

Default mode (safe on primary `mise-baseline` stack):
  - Checks Docker container health & port bindings (Odoo on 127.0.0.1 only, DB unexposed).
  - Checks HTTP /web/health and /web/login.
  - Checks HTTP authentication for manager@mise.local and cashier@mise.local.
  - Runs server-side access, catalog search, and AZN/az_AZ audit.
  - Verifies seed_baseline.py idempotency (no duplicates, no stock drift).

--full-disposable mode (touches ONLY an isolated project/DB/port and tears it down):
  - Runs clean bootstrap on mise-baseline-e2e (port 18069, DB mise_demo_e2e).
  - Executes the full Control Shift (+48 AZN, T-shirt M=10, L=8, Service 0 stock moves).
  - Re-runs seed_baseline.py AFTER orders to prove zero duplicates & zero stock drift.
  - Runs audit_access.py on the populated database.
  - Restarts containers with `docker compose down` (NO -v) + `up -d` and verifies
    all orders, stock quantities, and filestore attachment survive restart.
  - Tears down ONLY the disposable environment with `down -v`.
"""

from __future__ import annotations

import argparse
import base64
import json
import os
import subprocess
import sys
import urllib.error
import urllib.request
from pathlib import Path

from bootstrap import (
    ROOT_DIR,
    compose_cmd,
    parse_env_file,
    run_cmd,
    run_seed,
    wait_for_db_healthy,
    wait_for_odoo_health,
)

SCRIPTS_DIR = ROOT_DIR / "scripts"
SHIFT_SCRIPT = SCRIPTS_DIR / "run_control_shift.py"
AUDIT_SCRIPT = SCRIPTS_DIR / "audit_access.py"


def run_odoo_shell_script(
    env_file: Path,
    project_name: str,
    db_name: str,
    proc_env: dict[str, str],
    script_bytes: bytes,
    marker: str,
) -> dict[str, object]:
    res = run_cmd(
        compose_cmd(
            env_file,
            project_name,
            "exec",
            "-T",
            "-e",
            "PYTHONIOENCODING=utf-8",
            "odoo",
            "/entrypoint.sh",
            "odoo",
            "shell",
            "-d",
            db_name,
            "--no-http",
        ),
        env=proc_env,
        input_bytes=script_bytes,
    )
    stdout = res.stdout.decode("utf-8", errors="replace")
    stderr = res.stderr.decode("utf-8", errors="replace")
    for line in stdout.splitlines():
        if line.startswith(marker):
            return json.loads(line.split(marker, 1)[1].strip())
    raise RuntimeError(f"Маркер {marker} не найден.\nSTDOUT:\n{stdout}\nSTDERR:\n{stderr}")


def check_container_ports_and_health(
    env_file: Path, project_name: str, port: int, proc_env: dict[str, str]
) -> dict[str, object]:
    out = {}
    for svc in ("db", "odoo"):
        cid_res = run_cmd(compose_cmd(env_file, project_name, "ps", "-q", svc), env=proc_env)
        cid = cid_res.stdout.decode("utf-8", errors="replace").strip()
        assert cid, f"Контейнер {svc} не запущен."
        inspect = run_cmd(
            [
                "docker",
                "inspect",
                "--format",
                "{{json .State.Health.Status}}|{{json .NetworkSettings.Ports}}",
                cid,
            ],
            env=proc_env,
        )
        health_raw, ports_raw = inspect.stdout.decode("utf-8", errors="replace").strip().split("|", 1)
        health = json.loads(health_raw)
        ports = json.loads(ports_raw)
        assert health == "healthy", f"Сервис {svc} имеет статус health={health!r}, ожидалось 'healthy'."
        out[svc] = {"health": health, "ports": ports}

    # Verify PostgreSQL has no host port bindings.
    for key, bindings in (out["db"]["ports"] or {}).items():
        assert not bindings, f"PostgreSQL не должен публиковать порты наружу: {key} -> {bindings}"

    # Verify Odoo binds strictly to 127.0.0.1:<port>.
    odoo_bindings = (out["odoo"]["ports"] or {}).get("8069/tcp") or []
    assert odoo_bindings, "Порт Odoo 8069/tcp не опубликован."
    for b in odoo_bindings:
        assert b.get("HostIp") == "127.0.0.1", f"Odoo должен слушать только 127.0.0.1, найдено: {b}"
        assert str(b.get("HostPort")) == str(port), f"Ожидался порт {port}, найдено: {b}"
    return out


def check_http_and_auth(port: int, db_name: str, env_vars: dict[str, str]) -> dict[str, object]:
    # 1. /web/health
    with urllib.request.urlopen(f"http://127.0.0.1:{port}/web/health", timeout=10) as resp:
        assert resp.status == 200
        health_body = json.loads(resp.read().decode("utf-8"))
        assert health_body.get("status") == "pass"

    # 2. /web/login
    with urllib.request.urlopen(f"http://127.0.0.1:{port}/web/login", timeout=10) as resp:
        assert resp.status == 200
        login_html = resp.read().decode("utf-8", errors="replace")
        assert "login" in login_html.lower()

    # 3. /web/session/authenticate for manager & cashier
    auth_results = {}
    for role, login, pw_key in (
        ("manager", "manager@mise.local", "MISE_MANAGER_PASSWORD"),
        ("cashier", "cashier@mise.local", "MISE_CASHIER_PASSWORD"),
    ):
        payload = json.dumps(
            {
                "jsonrpc": "2.0",
                "params": {"db": db_name, "login": login, "password": env_vars[pw_key]},
            }
        ).encode("utf-8")
        req = urllib.request.Request(
            f"http://127.0.0.1:{port}/web/session/authenticate",
            data=payload,
            headers={"Content-Type": "application/json"},
            method="POST",
        )
        with urllib.request.urlopen(req, timeout=15) as resp:
            assert resp.status == 200
            data = json.loads(resp.read().decode("utf-8"))
        assert "result" in data and data["result"].get("uid"), f"Не удалось войти под {login}: {data}"
        auth_results[role] = {
            "uid": data["result"]["uid"],
            "username": data["result"].get("username"),
            "name": data["result"].get("name"),
            "db": data["result"].get("db"),
        }
    return {"health": health_body, "auth": auth_results}


def snapshot_state(env_file: Path, project_name: str, db_name: str, proc_env: dict[str, str]) -> dict[str, object]:
    code = """
import json
wh = env['stock.warehouse'].sudo().search([], limit=1)
m = env.ref('mise_baseline.prod_tshirt_m')
l = env.ref('mise_baseline.prod_tshirt_l')
orders = env['pos.order'].sudo().search([('state', 'in', ['paid', 'done'])])
snap = {
    'pos_config_count': env['pos.config'].sudo().search_count([]),
    'pos_category_count': env['pos.category'].sudo().search_count([]),
    'product_template_count': env['product.template'].sudo().search_count([]),
    'product_product_count': env['product.product'].sudo().search_count([]),
    'payment_method_count': env['pos.payment.method'].sudo().search_count([]),
    'order_count': len(orders),
    'net_sales': round(sum(orders.mapped('amount_total')), 2),
    'qty_m': float(m.with_context(warehouse_id=wh.id).qty_available),
    'qty_l': float(l.with_context(warehouse_id=wh.id).qty_available),
}
print('MISE_SNAP:' + json.dumps(snap))
""".encode("utf-8")
    return run_odoo_shell_script(env_file, project_name, db_name, proc_env, code, "MISE_SNAP:")


def verify_persistence_attachment(
    env_file: Path,
    project_name: str,
    db_name: str,
    proc_env: dict[str, str],
    attachment_id: int,
    expected_text: str,
) -> dict[str, object]:
    code = f"""
import base64, json
att = env['ir.attachment'].sudo().browse({attachment_id})
raw = base64.b64decode(att.datas).decode('utf-8') if att.exists() and att.datas else None
print('MISE_PERSIST:' + json.dumps({{'exists': bool(att.exists()), 'store_fname': att.store_fname, 'content': raw}}))
""".encode("utf-8")
    res = run_odoo_shell_script(env_file, project_name, db_name, proc_env, code, "MISE_PERSIST:")
    assert res["exists"], "Вложение не найдено после перезапуска."
    assert res["content"] == expected_text, f"Содержимое filestore искажено: {res}"
    return res


def run_idempotency_check(
    env_file: Path,
    project_name: str,
    db_name: str,
    env_vars: dict[str, str],
    proc_env: dict[str, str],
) -> dict[str, object]:
    before = snapshot_state(env_file, project_name, db_name, proc_env)
    seed_res = run_seed(env_file, project_name, db_name, env_vars, proc_env)
    stock_actions = {k: v.get("action") for k, v in (seed_res.get("stock") or {}).items()}
    assert all(a == "skipped" for a in stock_actions.values()), (
        f"Повторный запуск seed не должен повторно начислять остатки: {stock_actions}"
    )
    after = snapshot_state(env_file, project_name, db_name, proc_env)
    assert before == after, f"Нарушена идемпотентность seed!\nДо: {before}\nПосле: {after}"
    return {
        "before": before,
        "after": after,
        "seed_stock_actions": stock_actions,
        "identical": True,
    }


def run_full_disposable(env_file: Path, env_vars: dict[str, str]) -> dict[str, object]:
    project_name = "mise-baseline-e2e"
    port = 18069
    db_name = "mise_demo_e2e"
    proc_env = os.environ.copy()
    proc_env.update(env_vars)
    proc_env["COMPOSE_PROJECT_NAME"] = project_name
    proc_env["ODOO_PORT"] = str(port)
    proc_env["ODOO_DB"] = db_name

    report: dict[str, object] = {
        "mode": "full-disposable",
        "project": project_name,
        "db": db_name,
        "port": port,
    }
    try:
        print("[verify-e2e] 1. Полный запуск bootstrap на одноразовой БД...")
        run_cmd(
            [
                sys.executable,
                str(SCRIPTS_DIR / "bootstrap.py"),
                "--env-file",
                str(env_file),
                "--project-name",
                project_name,
                "--port",
                str(port),
                "--db",
                db_name,
            ],
            env=proc_env,
            capture=False,
        )

        print("[verify-e2e] 2. Проверка портов и healthcheck контейнеров...")
        report["containers"] = check_container_ports_and_health(env_file, project_name, port, proc_env)

        print("[verify-e2e] 3. Проверка HTTP /web/health, /web/login и входа пользователей...")
        report["http"] = check_http_and_auth(port, db_name, env_vars)

        print("[verify-e2e] 4. Выполнение контрольной смены (+48 AZN)...")
        shift = run_odoo_shell_script(
            env_file, project_name, db_name, proc_env, SHIFT_SCRIPT.read_bytes(), "MISE_SHIFT_RESULT:"
        )
        assert shift["stage1_retail"]["net_sales_delta"] == 25.0
        assert shift["stage1_retail"]["qty_m_after_order"] == shift["baseline"]["qty_tshirt_m"] - 1.0
        assert shift["stage1_retail"]["qty_l_after_order"] == shift["baseline"]["qty_tshirt_l"]
        assert len(shift["stage1_retail"]["pickings_after_order"]) >= 1
        assert shift["stage1_retail"]["line_total_cost"] == 14.0
        assert shift["stage1_retail"]["line_margin"] == 11.0
        assert shift["stage2_cafe"]["net_sales_delta"] == 33.0
        assert shift["stage3_services"]["net_sales_delta"] == 73.0
        assert shift["stage3_services"]["picking_count"] == 0
        assert shift["stage3_services"]["service_stock_moves_created"] == 0
        assert shift["stage4_refund"]["net_sales_delta"] == 48.0
        assert shift["stage4_refund"]["qty_m_after_refund_before_close"] == shift["baseline"]["qty_tshirt_m"]
        assert shift["stage4_refund"]["qty_l_after_refund_before_close"] == shift["baseline"]["qty_tshirt_l"]
        assert len(shift["stage4_refund"]["pickings_after_refund"]) >= 1
        assert shift["final"]["net_sales_delta"] == 48.0
        assert shift["final"]["total_tax"] == 0.0
        assert shift["final"]["qty_tshirt_m_final"] == shift["baseline"]["qty_tshirt_m"]
        assert shift["final"]["qty_tshirt_l_final"] == shift["baseline"]["qty_tshirt_l"]
        assert shift["final"]["service_stock_moves_total"] == 0
        report["control_shift"] = shift

        print("[verify-e2e] 5. Повторный запуск seed после проведённых заказов...")
        report["idempotency_post_orders"] = run_idempotency_check(
            env_file, project_name, db_name, env_vars, proc_env
        )

        print("[verify-e2e] 6. Аудит прав доступа, поиска по каталогу и AZN/az_AZ...")
        report["access_audit"] = run_odoo_shell_script(
            env_file, project_name, db_name, proc_env, AUDIT_SCRIPT.read_bytes(), "MISE_AUDIT_RESULT:"
        )

        print("[verify-e2e] 7. Проверка сохранения БД и filestore после docker compose down/up...")
        pre_restart = snapshot_state(env_file, project_name, db_name, proc_env)
        att_info = shift["final"]["attachment"]
        run_cmd(compose_cmd(env_file, project_name, "down"), env=proc_env, capture=False)
        run_cmd(compose_cmd(env_file, project_name, "up", "-d"), env=proc_env, capture=False)
        wait_for_db_healthy(env_file, project_name, proc_env)
        wait_for_odoo_health(port)
        post_restart = snapshot_state(env_file, project_name, db_name, proc_env)
        assert pre_restart == post_restart, (
            f"Данные изменились после перезапуска!\nДо: {pre_restart}\nПосле: {post_restart}"
        )
        persist_att = verify_persistence_attachment(
            env_file,
            project_name,
            db_name,
            proc_env,
            att_info["id"],
            att_info["expected_text"],
        )
        report["persistence_after_restart"] = {
            "snapshot_before": pre_restart,
            "snapshot_after": post_restart,
            "attachment": persist_att,
            "preserved": True,
        }
        return report
    finally:
        print(f"[verify-e2e] 8. Очистка одноразового окружения {project_name} (down -v)...")
        run_cmd(
            compose_cmd(env_file, project_name, "down", "-v", "--remove-orphans"),
            env=proc_env,
            capture=False,
            check=False,
        )


def run_primary_check(env_file: Path, env_vars: dict[str, str], args) -> dict[str, object]:
    project_name = args.project_name or env_vars.get("COMPOSE_PROJECT_NAME") or "mise-baseline"
    port = args.port or int(env_vars.get("ODOO_PORT") or "8069")
    db_name = args.db or env_vars.get("ODOO_DB") or "mise_demo"

    proc_env = os.environ.copy()
    proc_env.update(env_vars)
    proc_env["COMPOSE_PROJECT_NAME"] = project_name
    proc_env["ODOO_PORT"] = str(port)
    proc_env["ODOO_DB"] = db_name

    report: dict[str, object] = {
        "mode": "primary-non-destructive",
        "project": project_name,
        "db": db_name,
        "port": port,
    }
    report["containers"] = check_container_ports_and_health(env_file, project_name, port, proc_env)
    report["http"] = check_http_and_auth(port, db_name, env_vars)
    report["access_audit"] = run_odoo_shell_script(
        env_file, project_name, db_name, proc_env, AUDIT_SCRIPT.read_bytes(), "MISE_AUDIT_RESULT:"
    )
    report["idempotency"] = run_idempotency_check(env_file, project_name, db_name, env_vars, proc_env)
    return report


def main() -> int:
    parser = argparse.ArgumentParser(description="Verify Mise Odoo 19 Community baseline")
    parser.add_argument("--env-file", default=".env", help="Path to env file (default: .env)")
    parser.add_argument("--project-name", default=None, help="Override COMPOSE_PROJECT_NAME")
    parser.add_argument("--port", type=int, default=None, help="Override ODOO_PORT")
    parser.add_argument("--db", default=None, help="Override ODOO_DB")
    parser.add_argument(
        "--full-disposable",
        action="store_true",
        help="Run full Control Shift + restart persistence test on disposable mise-baseline-e2e stack",
    )
    parser.add_argument("--output-json", default=None, help="Write JSON report to file")
    args = parser.parse_args()

    env_file = Path(args.env_file)
    if not env_file.is_absolute():
        env_file = ROOT_DIR / env_file
    env_vars = parse_env_file(env_file)

    if args.full_disposable:
        report = run_full_disposable(env_file, env_vars)
    else:
        report = run_primary_check(env_file, env_vars, args)

    text = json.dumps(report, ensure_ascii=False, indent=2)
    if args.output_json:
        out_path = Path(args.output_json)
        out_path.write_text(text, encoding="utf-8")
        print(f"[verify] Отчёт сохранён в {out_path}")
    print(text)
    return 0


if __name__ == "__main__":
    sys.exit(main())
