"""Optional, disabled-by-default HTTP adapter for the Sprint 01 Odoo baseline.

Zero dependency on the `odoo` Python package. Uses only Python stdlib (`urllib`/`json`).
Designed strictly for one-time read-only reference or catalog snapshot inspection,
NEVER for dual-writing live transactions.
"""

from __future__ import annotations

import json
import os
import urllib.request
from dataclasses import dataclass

from .contracts import AdapterDisabledError, ExternalCatalogItem


@dataclass(frozen=True)
class OdooAdapterConfig:
    enabled: bool
    base_url: str
    database: str
    timeout_s: int = 10

    @classmethod
    def from_env(cls) -> "OdooAdapterConfig":
        raw = os.environ.get("MISE_ODOO_ADAPTER_ENABLED", "false").strip().lower()
        return cls(
            enabled=raw in ("1", "true", "yes", "on"),
            base_url=os.environ.get("MISE_ODOO_BASE_URL", "http://127.0.0.1:8069").rstrip("/"),
            database=os.environ.get("MISE_ODOO_DB", "mise_demo"),
            timeout_s=int(os.environ.get("MISE_ODOO_TIMEOUT_SECONDS", "10")),
        )


class OdooReadOnlyAdapter:
    """Read-only adapter communicating with Odoo over HTTP JSON APIs only when enabled."""

    def __init__(self, config: OdooAdapterConfig | None = None) -> None:
        self.config = config or OdooAdapterConfig.from_env()

    def _ensure_enabled(self) -> None:
        if not self.config.enabled:
            raise AdapterDisabledError(
                "Odoo adapter is disabled (MISE_ODOO_ADAPTER_ENABLED=false). "
                "Mise runs independently without Odoo."
            )

    def health_check(self) -> dict[str, object]:
        self._ensure_enabled()
        url = f"{self.config.base_url}/web/health"
        with urllib.request.urlopen(url, timeout=self.config.timeout_s) as resp:
            payload = json.loads(resp.read().decode("utf-8"))
        return {"adapter": "odoo-readonly", "url": url, "status": payload.get("status")}

    def fetch_catalog_snapshot(self) -> list[ExternalCatalogItem]:
        """Placeholder read-only snapshot hook; requires explicit Odoo API token when activated."""
        self._ensure_enabled()
        raise NotImplementedError(
            "Configure an Odoo JSON-2 Bearer API key before enabling live catalog snapshot import."
        )
