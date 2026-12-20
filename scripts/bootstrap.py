#!/usr/bin/env python3
"""Bootstrap reproducible local Odoo 19 Community + PostgreSQL 16 environment for Mise."""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

ROOT_DIR = Path(__file__).resolve().parent.parent
COMPOSE_FILE = ROOT_DIR / "compose.yaml"
SEED_SCRIPT = ROOT_DIR / "scripts" / "seed_baseline.py"
REQUIRED_MODULES = ("stock", "point_of_sale", "pos_restaurant")
REQUIRED_ENV_VARS = (
    "POSTGRES_PASSWORD",
    "ODOO_ADMIN_PASSWORD",
    "MISE_MANAGER_PASSWORD",
    "MISE_CASHIER_PASSWORD",
)
DB_NAME_RE = re.compile(r"^[A-Za-z0-9_]+$")


def parse_env_file(path: Path) -> dict[str, str]:
    if not path.exists():
        raise FileNotFoundError(
            f"Не найден файл окружения: {path}. Скопируйте .env.example в .env и заполните пароли."
        )
    values: dict[str, str] = {}
    for raw_line in path.read_text(encoding="utf-8").splitlines():
        line = raw_line.strip()
        if not line or line.startswith("#") or "=" not in line:
            continue
        key, val = line.split("=", 1)
        key = key.strip()
        val = val.strip()
        if len(val) >= 2 and val[0] == val[-1] and val[0] in ("'", '"'):
            val = val[1:-1]
        values[key] = val
    return values


def run_cmd(
    args: list[str],
    *,
    env: dict[str, str],
    input_bytes: bytes | None = None,
    capture: bool = True,
    check: bool = True,
) -> subprocess.CompletedProcess[bytes]:
    result = subprocess.run(
        args,
        cwd=str(ROOT_DIR),
        env=env,
        input=input_bytes,
        capture_output=capture,
        check=False,
    )
    if check and result.returncode != 0:
        stdout = result.stdout.decode("utf-8", errors="replace") if result.stdout else ""
        stderr = result.stderr.decode("utf-8", errors="replace") if result.stderr else ""
        raise RuntimeError(
            f"Команда завершилась с кодом {result.returncode}: {' '.join(args)}\n"
            f"STDOUT:\n{stdout}\nSTDERR:\n{stderr}"
        )
    return result


def compose_cmd(env_file: Path, project_name: str, *extra: str) -> list[str]:
    return [
        "docker",
        "compose",
        "-f",
        str(COMPOSE_FILE),
        "--env-file",
        str(env_file),
        "-p",
        project_name,
        *extra,
    ]


def wait_for_db_healthy(
    env_file: Path, project_name: str, proc_env: dict[str, str], timeout_s: int = 120
) -> None:
    res = run_cmd(
        compose_cmd(env_file, project_name, "ps", "-q", "db"),
        env=proc_env,
    )
    container_id = res.stdout.decode("utf-8", errors="replace").strip()
    if not container_id:
        raise RuntimeError("Контейнер db не найден после docker compose up -d db.")

    deadline = time.time() + timeout_s
    while time.time() < deadline:
        inspect = run_cmd(
            [
                "docker",
                "inspect",
                "--format",
                "{{if .State.Health}}{{.State.Health.Status}}{{else}}{{.State.Status}}{{end}}",
                container_id,
            ],
            env=proc_env,
        )
        status = inspect.stdout.decode("utf-8", errors="replace").strip()
        if status == "healthy":
            return
        if status in ("exited", "dead"):
            raise RuntimeError(f"Контейнер db неожиданно остановился: {status}")
        time.sleep(2)
    raise TimeoutError(f"Контейнер db не перешёл в состояние healthy за {timeout_s} с.")


def wait_for_odoo_health(port: int, timeout_s: int = 180) -> dict[str, object]:
    url = f"http://127.0.0.1:{port}/web/health"
    deadline = time.time() + timeout_s
    last_error = ""
    while time.time() < deadline:
        try:
            with urllib.request.urlopen(url, timeout=5) as resp:
                body = resp.read().decode("utf-8", errors="replace")
                if resp.status == 200:
                    payload = json.loads(body)
                    if payload.get("status") == "pass":
                        return payload
                    last_error = f"unexpected payload: {body}"
        except (urllib.error.URLError, json.JSONDecodeError, TimeoutError, OSError) as exc:
            last_error = str(exc)
        time.sleep(2)
    raise TimeoutError(f"Odoo не ответил 200 pass на {url} за {timeout_s} с ({last_error}).")


def db_exists(
    env_file: Path,
    project_name: str,
    pg_user: str,
    db_name: str,
    proc_env: dict[str, str],
) -> bool:
    sql = f"SELECT 1 FROM pg_database WHERE datname = '{db_name}'"
    res = run_cmd(
        compose_cmd(
            env_file,
            project_name,
            "exec",
            "-T",
            "db",
            "psql",
            "-U",
            pg_user,
            "-d",
            "postgres",
            "-tAc",
            sql,
        ),
        env=proc_env,
    )
    return res.stdout.decode("utf-8", errors="replace").strip() == "1"


def missing_modules(
    env_file: Path,
    project_name: str,
    pg_user: str,
    db_name: str,
    proc_env: dict[str, str],
) -> list[str]:
    names_sql = ",".join(f"'{m}'" for m in REQUIRED_MODULES)
    sql = f"SELECT name FROM ir_module_module WHERE name IN ({names_sql}) AND state = 'installed'"
    res = run_cmd(
        compose_cmd(
            env_file,
            project_name,
            "exec",
            "-T",
            "db",
            "psql",
            "-U",
            pg_user,
            "-d",
            db_name,
            "-tAc",
            sql,
        ),
        env=proc_env,
        check=False,
    )
    if res.returncode != 0:
        return list(REQUIRED_MODULES)
    installed = {
        line.strip()
        for line in res.stdout.decode("utf-8", errors="replace").splitlines()
        if line.strip()
    }
    return [m for m in REQUIRED_MODULES if m not in installed]


def init_or_update_modules(
    env_file: Path,
    project_name: str,
    db_name: str,
    modules: list[str],
    proc_env: dict[str, str],
    *,
    is_new_db: bool,
) -> None:
    mod_csv = ",".join(modules)
    cmd = compose_cmd(
        env_file,
        project_name,
        "run",
        "--rm",
        "--no-deps",
        "odoo",
        "odoo",
        "-d",
        db_name,
        "-i",
        mod_csv,
        "--without-demo=True",
        "--stop-after-init",
    )
    if is_new_db:
        cmd.extend(["--load-language=ru_RU"])
    print(f"[bootstrap] {'Инициализация новой БД' if is_new_db else 'Доустановка модулей'}: {db_name} ({mod_csv})")
    run_cmd(cmd, env=proc_env, capture=False)


def run_seed(
    env_file: Path,
    project_name: str,
    db_name: str,
    env_vars: dict[str, str],
    proc_env: dict[str, str],
) -> dict[str, object]:
    seed_bytes = SEED_SCRIPT.read_bytes()
    cmd = compose_cmd(
        env_file,
        project_name,
        "exec",
        "-T",
        "-e",
        "PYTHONIOENCODING=utf-8",
        "-e",
        f"ODOO_ADMIN_PASSWORD={env_vars['ODOO_ADMIN_PASSWORD']}",
        "-e",
        f"MISE_MANAGER_PASSWORD={env_vars['MISE_MANAGER_PASSWORD']}",
        "-e",
        f"MISE_CASHIER_PASSWORD={env_vars['MISE_CASHIER_PASSWORD']}",
        "odoo",
        "/entrypoint.sh",
        "odoo",
        "shell",
        "-d",
        db_name,
        "--no-http",
    )
    print(f"[bootstrap] Применение идемпотентного seed в БД {db_name}...")
    res = run_cmd(cmd, env=proc_env, input_bytes=seed_bytes)
    stdout = res.stdout.decode("utf-8", errors="replace")
    stderr = res.stderr.decode("utf-8", errors="replace")
    for line in stdout.splitlines():
        if line.startswith("MISE_SEED_RESULT:"):
            return json.loads(line.split("MISE_SEED_RESULT:", 1)[1].strip())
    raise RuntimeError(
        f"seed_baseline.py не вернул MISE_SEED_RESULT.\nSTDOUT:\n{stdout}\nSTDERR:\n{stderr}"
    )


def main() -> int:
    parser = argparse.ArgumentParser(description="Bootstrap Mise Odoo 19 Community stack")
    parser.add_argument("--env-file", default=".env", help="Path to env file (default: .env)")
    parser.add_argument("--project-name", default=None, help="Override COMPOSE_PROJECT_NAME")
    parser.add_argument("--port", type=int, default=None, help="Override ODOO_PORT")
    parser.add_argument("--db", default=None, help="Override ODOO_DB")
    parser.add_argument("--skip-seed", action="store_true", help="Skip seed_baseline.py execution")
    args = parser.parse_args()

    env_file = Path(args.env_file)
    if not env_file.is_absolute():
        env_file = ROOT_DIR / env_file

    env_vars = parse_env_file(env_file)
    missing_vars = [k for k in REQUIRED_ENV_VARS if not env_vars.get(k)]
    if missing_vars:
        print(
            f"Ошибка: не заполнены обязательные переменные в {env_file}: {', '.join(missing_vars)}",
            file=sys.stderr,
        )
        return 2

    project_name = args.project_name or env_vars.get("COMPOSE_PROJECT_NAME") or "mise-baseline"
    port = args.port or int(env_vars.get("ODOO_PORT") or "8069")
    db_name = args.db or env_vars.get("ODOO_DB") or "mise_demo"
    pg_user = env_vars.get("POSTGRES_USER") or "odoo"

    if not DB_NAME_RE.match(db_name):
        print(f"Ошибка: недопустимое имя базы данных: {db_name!r}", file=sys.stderr)
        return 2

    proc_env = os.environ.copy()
    proc_env.update(env_vars)
    proc_env["COMPOSE_PROJECT_NAME"] = project_name
    proc_env["ODOO_PORT"] = str(port)
    proc_env["ODOO_DB"] = db_name

    print(f"[bootstrap] Запуск PostgreSQL (project={project_name}, db={db_name}, port={port})...")
    run_cmd(compose_cmd(env_file, project_name, "up", "-d", "db"), env=proc_env, capture=False)
    wait_for_db_healthy(env_file, project_name, proc_env)
    print("[bootstrap] PostgreSQL готов (healthy).")

    if not db_exists(env_file, project_name, pg_user, db_name, proc_env):
        init_or_update_modules(
            env_file,
            project_name,
            db_name,
            ["base", *REQUIRED_MODULES],
            proc_env,
            is_new_db=True,
        )
    else:
        print(f"[bootstrap] База данных {db_name} уже существует — перезапись не выполняется.")
        to_install = missing_modules(env_file, project_name, pg_user, db_name, proc_env)
        if to_install:
            init_or_update_modules(
                env_file,
                project_name,
                db_name,
                to_install,
                proc_env,
                is_new_db=False,
            )

    print(f"[bootstrap] Запуск Odoo на http://127.0.0.1:{port} ...")
    run_cmd(compose_cmd(env_file, project_name, "up", "-d", "odoo"), env=proc_env, capture=False)
    health = wait_for_odoo_health(port)
    print(f"[bootstrap] Odoo готов: {json.dumps(health, ensure_ascii=False)}")

    if not args.skip_seed:
        seed_result = run_seed(env_file, project_name, db_name, env_vars, proc_env)
        print("[bootstrap] Seed завершён:")
        print(json.dumps(seed_result, ensure_ascii=False, indent=2))

    print(f"[bootstrap] Готово. Вход в систему: http://127.0.0.1:{port}/web/login")
    return 0


if __name__ == "__main__":
    sys.exit(main())
