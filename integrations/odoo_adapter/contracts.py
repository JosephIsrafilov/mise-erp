"""Abstract read-only contract for optional legacy ERP integration."""

from __future__ import annotations

from dataclasses import dataclass
from typing import Protocol


class AdapterDisabledError(RuntimeError):
    """Raised when an optional external ERP adapter is invoked while disabled."""


@dataclass(frozen=True)
class ExternalCatalogItem:
    external_id: str
    sku: str
    name: str
    list_price: str
    currency: str
    category: str


class ExternalERPAdapter(Protocol):
    """Read-only migration/import contract.

    Intentionally excludes dual-write methods for sales, payments, or inventory moves:
    Mise owns a single authoritative ledger and never double-posts business operations.
    """

    def health_check(self) -> dict[str, object]:
        ...

    def fetch_catalog_snapshot(self) -> list[ExternalCatalogItem]:
        ...
