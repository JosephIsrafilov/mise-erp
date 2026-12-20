"""Verify zero runtime/code dependency on Odoo in Mise core and disabled-by-default adapter."""

from __future__ import annotations

import ast
import importlib.util
from pathlib import Path

from django.conf import settings


def _iter_python_files(root: Path):
    for path in root.rglob("*.py"):
        if "migrations" in path.parts or "tests" in path.parts:
            continue
        yield path


def test_backend_has_zero_odoo_imports():
    backend_root = Path(settings.BASE_DIR)
    offenders: list[str] = []
    for py_file in _iter_python_files(backend_root):
        tree = ast.parse(py_file.read_text(encoding="utf-8"), filename=str(py_file))
        for node in ast.walk(tree):
            if isinstance(node, ast.Import):
                for alias in node.names:
                    if alias.name == "odoo" or alias.name.startswith("odoo.") or "odoo_adapter" in alias.name:
                        offenders.append(f"{py_file}: import {alias.name}")
            elif isinstance(node, ast.ImportFrom):
                mod = node.module or ""
                if mod == "odoo" or mod.startswith("odoo.") or "odoo_adapter" in mod:
                    offenders.append(f"{py_file}: from {mod} import ...")
    assert not offenders, f"Forbidden Odoo coupling detected: {offenders}"


def test_odoo_adapter_disabled_by_default_and_no_dual_write(monkeypatch):
    monkeypatch.delenv("MISE_ODOO_ADAPTER_ENABLED", raising=False)
    repo_root = Path(settings.BASE_DIR).parent
    adapter_path = repo_root / "integrations" / "odoo_adapter" / "adapter.py"
    contracts_path = repo_root / "integrations" / "odoo_adapter" / "contracts.py"
    if not adapter_path.exists():
        # Inside Docker container only backend/ is mounted — verify setting default.
        assert settings.MISE_ODOO_ADAPTER_ENABLED is False
        return

    import sys

    sys.path.insert(0, str(repo_root))
    try:
        spec_c = importlib.util.spec_from_file_location("integrations.odoo_adapter.contracts", contracts_path)
        mod_c = importlib.util.module_from_spec(spec_c)
        sys.modules["integrations.odoo_adapter.contracts"] = mod_c
        spec_c.loader.exec_module(mod_c)

        spec_a = importlib.util.spec_from_file_location("integrations.odoo_adapter.adapter", adapter_path)
        mod_a = importlib.util.module_from_spec(spec_a)
        sys.modules["integrations.odoo_adapter.adapter"] = mod_a
        spec_a.loader.exec_module(mod_a)

        adapter = mod_a.OdooReadOnlyAdapter()
        assert adapter.config.enabled is False
        assert not hasattr(adapter, "write_sale")
        assert not hasattr(adapter, "sync_order")
        try:
            adapter.health_check()
            raise AssertionError("Expected AdapterDisabledError")
        except mod_c.AdapterDisabledError:
            pass
    finally:
        sys.path.remove(str(repo_root))
