"""Canonical RBAC permission codes and all 8 Mise system roles."""

from __future__ import annotations

PERMISSION_DEFINITIONS: list[tuple[str, str, str, str]] = [
    # (code, name, category, description)
    ("org.manage", "Manage organization", "organization", "Edit organization settings and structure"),
    ("company.view", "View companies", "organization", "View assigned companies"),
    ("company.manage", "Manage companies", "organization", "Create and edit companies"),
    ("branch.view", "View branches", "organization", "View assigned branches"),
    ("branch.manage", "Manage branches", "organization", "Create and edit branches"),
    ("warehouse.view", "View warehouses", "inventory", "View assigned warehouses"),
    ("warehouse.manage", "Manage warehouses", "inventory", "Manage warehouse stock settings"),
    ("profile.view", "View business profile", "profiles", "Read branch business mode and template"),
    ("profile.manage", "Manage business profile", "profiles", "Change business mode, template, and flags"),
    ("category.view", "View categories", "catalog", "Read configured product/service categories"),
    ("category.manage", "Manage categories", "catalog", "Create, edit, or disable configurable categories"),
    ("pos.sell", "Create POS sales", "pos", "Sell items, dishes, or services at assigned branch"),
    ("pos.refund", "Issue POS refunds", "pos", "Process refunds against existing sales"),
    ("tables.manage", "Manage dining tables", "restaurant", "Open and manage dining room tables"),
    ("kitchen.view", "View kitchen queue", "restaurant", "View preparation queue without payment/cost data"),
    ("finance.view_cost", "View cost prices", "finance", "Read purchase costs and cost basis"),
    ("finance.view_margin", "View margins", "finance", "Read gross margin metrics"),
    ("finance.view_profit", "View profit", "finance", "Read gross/net profit metrics"),
    ("finance.view_reports", "View financial reports", "finance", "Access financial and sales summary reports"),
    ("admin.settings", "Admin settings", "admin", "Change administrative platform settings"),
    ("users.manage", "Manage users & memberships", "admin", "Assign users, roles, and branch scopes"),
    ("audit.view", "View audit logs", "security", "Read tenant-scoped audit trail"),
]

ALL_PERMISSION_CODES = [item[0] for item in PERMISSION_DEFINITIONS]

ROLE_DEFINITIONS: dict[str, dict[str, object]] = {
    "owner": {
        "name": "Owner",
        "description": "Full access across all owned organizations, companies, branches, and financials.",
        "permissions": ALL_PERMISSION_CODES,
    },
    "administrator": {
        "name": "Administrator",
        "description": "Platform and organization administrator with settings, user management, and audit access.",
        "permissions": ALL_PERMISSION_CODES,
    },
    "manager": {
        "name": "Manager",
        "description": "Branch/company operations manager with profile, category, and financial visibility (no admin settings).",
        "permissions": [
            "company.view",
            "branch.view",
            "warehouse.view",
            "profile.view",
            "profile.manage",
            "category.view",
            "category.manage",
            "pos.sell",
            "pos.refund",
            "tables.manage",
            "finance.view_cost",
            "finance.view_margin",
            "finance.view_profit",
            "finance.view_reports",
            "audit.view",
        ],
    },
    "cashier": {
        "name": "Cashier",
        "description": "POS operator restricted to assigned branch; NO access to cost, margin, profit, reports, or admin settings.",
        "permissions": [
            "branch.view",
            "profile.view",
            "category.view",
            "pos.sell",
            "pos.refund",
        ],
    },
    "accountant": {
        "name": "Accountant",
        "description": "Financial reconciliation, cost/margin/profit reporting, and audit trail access.",
        "permissions": [
            "company.view",
            "branch.view",
            "finance.view_cost",
            "finance.view_margin",
            "finance.view_profit",
            "finance.view_reports",
            "audit.view",
        ],
    },
    "warehouse_manager": {
        "name": "Warehouse Manager",
        "description": "Warehouse operations and stock cost visibility for assigned branches.",
        "permissions": [
            "branch.view",
            "warehouse.view",
            "warehouse.manage",
            "category.view",
            "finance.view_cost",
        ],
    },
    "waiter": {
        "name": "Waiter",
        "description": "Dining room table and order handling without financial or admin access.",
        "permissions": [
            "branch.view",
            "profile.view",
            "category.view",
            "pos.sell",
            "tables.manage",
        ],
    },
    "kitchen_staff": {
        "name": "Kitchen Staff",
        "description": "Kitchen preparation queue only; no pricing, payments, or customer data.",
        "permissions": [
            "branch.view",
            "profile.view",
            "kitchen.view",
        ],
    },
}

FINANCE_SENSITIVE_PERMS = ("finance.view_cost", "finance.view_margin", "finance.view_profit")
