from __future__ import annotations

from typing import Any

from .models import AuditLog

REDACTED_KEYS = {"password", "current_password", "new_password", "access", "refresh", "token", "secret"}


def _sanitize_metadata(metadata: dict[str, Any] | None) -> dict[str, Any]:
    if not metadata:
        return {}
    clean: dict[str, Any] = {}
    for key, value in metadata.items():
        if key.lower() in REDACTED_KEYS:
            clean[key] = "***"
        elif isinstance(value, dict):
            clean[key] = _sanitize_metadata(value)
        else:
            clean[key] = value
    return clean


def _extract_ip(request) -> str | None:
    if request is None:
        return None
    forwarded = request.META.get("HTTP_X_FORWARDED_FOR")
    if forwarded:
        return forwarded.split(",")[0].strip()
    return request.META.get("REMOTE_ADDR")


def record_audit_event(
    *,
    action: str,
    resource_type: str,
    resource_id: str = "",
    actor=None,
    actor_email: str = "",
    organization=None,
    company=None,
    branch=None,
    metadata: dict[str, Any] | None = None,
    request=None,
) -> AuditLog:
    resolved_actor = actor if getattr(actor, "is_authenticated", False) else None
    resolved_email = actor_email or (resolved_actor.email if resolved_actor else "")
    resolved_company = company or (branch.company if branch is not None else None)
    resolved_org = organization or (
        resolved_company.organization if resolved_company is not None else None
    )

    return AuditLog.objects.create(
        organization=resolved_org,
        company=resolved_company,
        branch=branch,
        actor=resolved_actor,
        actor_email=resolved_email,
        action=action,
        resource_type=resource_type,
        resource_id=str(resource_id or ""),
        metadata=_sanitize_metadata(metadata),
        ip_address=_extract_ip(request),
    )
