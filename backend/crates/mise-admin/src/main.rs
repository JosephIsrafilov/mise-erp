use std::collections::HashMap;
use std::env;

use anyhow::{bail, Context};
use chrono::{Duration, NaiveDate, Utc};
use clap::{Parser, Subcommand};
use mise_core::audit::record_audit_event;
use mise_core::db::create_pool;
use mise_core::decimal::{q4, ZERO};
use mise_core::password::{hash_password_django_pbkdf2, hash_pin_pbkdf2, verify_password_django};
use mise_core::AppConfig;
use mise_modules::inventory::{
    ensure_warehouse_locations_tx, get_default_location_tx, issue_stock_fifo_tx,
    load_location_ctx_tx, rebuild_stock_balances_for_company, receive_stock_tx,
};
use mise_modules::profiles::find_template;
use rust_decimal::Decimal;
use serde_json::{json, Value};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("../../migrations");

#[derive(Parser)]
#[command(
    name = "mise-admin",
    about = "Mise Rust administration, migration, seeding & verification CLI"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Apply SQLx schema migrations to a clean or already-adopted database.
    Migrate,
    /// Adopt an existing Django-created PostgreSQL schema safely without re-running DDL.
    AdoptDjangoSchema,
    /// Idempotently seed RBAC permissions/roles, demo orgs, companies, branches, profiles & users.
    SeedDemo,
    /// Idempotently seed 58 catalog products, attributes, suppliers, FIFO batches & inventory documents.
    SeedCatalog,
    /// Idempotently seed Sprint 04 POS hybrid/retail/service registers and the +48 AZN control-shift fixture.
    SeedPos,
    /// Idempotently seed Sprint 05 Döner/Fast-Casual branch, floor plan, PIN staff, modifiers, recipes, and active 25kg skewer.
    SeedDoner,
    /// Verify schema, bidirectional balances-vs-ledger parity, batches, reservations, transit, and movement versions.
    Verify,
    /// Read-only report of open in_transit transfer lines with missing or ambiguous batch linkage.
    TransitExceptions,
    /// Rebuild mise_stock_balances purely from immutable mise_stock_movements + active reservations.
    RebuildStock,
    /// Bulk-generate synthetic products + balances + batches for isolated performance benchmarks.
    BenchSeed {
        #[arg(long, default_value_t = 10000)]
        count: usize,
        #[arg(long, default_value = "MISE-RET")]
        company_code: String,
    },
}

const REQUIRED_TABLES: &[&str] = &[
    "mise_users",
    "mise_organizations",
    "mise_companies",
    "mise_branches",
    "mise_warehouses",
    "mise_business_profiles",
    "mise_category_configs",
    "mise_roles",
    "mise_permissions",
    "mise_memberships",
    "mise_audit_logs",
    "mise_uoms",
    "mise_brands",
    "mise_catalog_categories",
    "mise_attribute_definitions",
    "mise_attribute_values",
    "mise_products",
    "mise_product_variants",
    "mise_barcodes",
    "mise_stock_locations",
    "mise_stock_balances",
    "mise_stock_batches",
    "mise_stock_movements",
    "mise_stock_movement_allocations",
    "mise_stock_reservations",
    "mise_stock_transfers",
    "mise_stock_adjustments",
    "mise_inventory_counts",
    "mise_suppliers",
    "mise_purchase_orders",
    "mise_goods_receipts",
    "token_blacklist_outstandingtoken",
    "token_blacklist_blacklistedtoken",
];

async fn adopt_django_schema(pool: &PgPool) -> anyhow::Result<()> {
    let existing: Vec<String> = sqlx::query_scalar(
        "SELECT table_name FROM information_schema.tables WHERE table_schema = 'public'",
    )
    .fetch_all(pool)
    .await?;
    let missing: Vec<&&str> = REQUIRED_TABLES
        .iter()
        .filter(|t| !existing.iter().any(|e| e == **t))
        .collect();
    if !missing.is_empty() {
        bail!("Cannot adopt schema; missing tables: {:?}", missing);
    }

    let fk_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.table_constraints
         WHERE table_schema='public' AND constraint_type='FOREIGN KEY' AND table_name LIKE 'mise_%'",
    )
    .fetch_one(pool)
    .await?;
    let idx_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM pg_indexes WHERE schemaname='public' AND tablename LIKE 'mise_%'",
    )
    .fetch_one(pool)
    .await?;
    let chk_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.table_constraints
         WHERE table_schema='public' AND constraint_type='CHECK' AND table_name LIKE 'mise_%'",
    )
    .fetch_one(pool)
    .await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS _sqlx_migrations (
            version BIGINT PRIMARY KEY,
            description TEXT NOT NULL,
            installed_on TIMESTAMPTZ NOT NULL DEFAULT now(),
            success BOOLEAN NOT NULL,
            checksum BYTEA NOT NULL,
            execution_time BIGINT NOT NULL
        )",
    )
    .execute(pool)
    .await?;

    let first = MIGRATOR
        .iter()
        .next()
        .context("No SQLx migrations embedded")?;
    let already: Option<bool> =
        sqlx::query_scalar("SELECT success FROM _sqlx_migrations WHERE version = $1")
            .bind(first.version)
            .fetch_optional(pool)
            .await?;
    if already == Some(true) {
        println!(
            "Schema already adopted (version={}, fks={}, indexes={}, checks={}).",
            first.version, fk_count, idx_count, chk_count
        );
        return Ok(());
    }
    sqlx::query(
        "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time)
         VALUES ($1, $2, true, $3, 0)",
    )
    .bind(first.version)
    .bind(first.description.as_ref())
    .bind(first.checksum.as_ref())
    .execute(pool)
    .await?;

    println!(
        "Adopted Django schema as SQLx migration version={} ({}) — tables={}, fks={}, indexes={}, checks={}",
        first.version, first.description, REQUIRED_TABLES.len(), fk_count, idx_count, chk_count
    );
    println!("Next required steps: mise-admin migrate -> mise-admin verify -> mise-admin transit-exceptions");
    Ok(())
}

// ---------- RBAC + Demo Seed ----------

const PERMS: &[(&str, &str, &str, &str)] = &[
    (
        "org.manage",
        "Manage organization",
        "organization",
        "Edit organization settings and structure",
    ),
    (
        "company.view",
        "View companies",
        "organization",
        "View assigned companies",
    ),
    (
        "company.manage",
        "Manage companies",
        "organization",
        "Create and edit companies",
    ),
    (
        "branch.view",
        "View branches",
        "organization",
        "View assigned branches",
    ),
    (
        "branch.manage",
        "Manage branches",
        "organization",
        "Create and edit branches",
    ),
    (
        "warehouse.view",
        "View warehouses",
        "inventory",
        "View assigned warehouses",
    ),
    (
        "warehouse.manage",
        "Manage warehouses",
        "inventory",
        "Manage warehouse stock settings",
    ),
    (
        "profile.view",
        "View business profile",
        "profiles",
        "Read branch business mode and template",
    ),
    (
        "profile.manage",
        "Manage business profile",
        "profiles",
        "Change business mode, template, and flags",
    ),
    (
        "category.view",
        "View categories",
        "catalog",
        "Read configured product/service categories",
    ),
    (
        "category.manage",
        "Manage categories",
        "catalog",
        "Create, edit, or disable configurable categories",
    ),
    (
        "catalog.view",
        "View product catalog",
        "catalog",
        "Browse products, variants, attributes, brands, UoM, and price lists",
    ),
    (
        "catalog.manage",
        "Manage product catalog",
        "catalog",
        "Create, edit, archive, and bulk-update catalog items",
    ),
    (
        "inventory.view",
        "View inventory",
        "inventory",
        "View stock locations, balances, movements, and counts",
    ),
    (
        "inventory.manage",
        "Manage inventory",
        "inventory",
        "Post transfers, adjustments, reservations, and inventory counts",
    ),
    (
        "purchasing.view",
        "View purchasing",
        "purchasing",
        "View suppliers, purchase orders, and goods receipts",
    ),
    (
        "purchasing.manage",
        "Manage purchasing",
        "purchasing",
        "Create suppliers, purchase orders, and post goods receipts",
    ),
    (
        "pos.sell",
        "Create POS sales",
        "pos",
        "Sell items, dishes, or services at assigned branch",
    ),
    (
        "pos.refund",
        "Issue POS refunds",
        "pos",
        "Process refunds against existing sales",
    ),
    (
        "pos.refund.approve",
        "Approve POS refunds",
        "pos",
        "Approve and finalize customer refunds against completed sales",
    ),
    (
        "pos.void_after_prep",
        "Void after kitchen prep",
        "pos",
        "Authorize voiding order lines after cooking has started",
    ),
    (
        "tables.manage",
        "Manage dining tables",
        "restaurant",
        "Open and manage dining room tables",
    ),
    (
        "kitchen.view",
        "View kitchen queue",
        "restaurant",
        "View preparation queue without payment/cost data",
    ),
    (
        "kitchen.manage",
        "Manage kitchen queue & skewers",
        "restaurant",
        "Advance KDS line statuses and mount/close skewers",
    ),
    (
        "recipes.manage",
        "Manage recipes, modifiers & tables",
        "restaurant",
        "Configure dining zones, tables, modifiers, and versioned recipes",
    ),
    (
        "intelligence.view",
        "View radar & forecasts",
        "intelligence",
        "Read anti-fraud alerts, procurement forecasts, and menu matrix",
    ),
    (
        "finance.view_cost",
        "View cost prices",
        "finance",
        "Read purchase costs and cost basis",
    ),
    (
        "finance.view_margin",
        "View margins",
        "finance",
        "Read gross margin metrics",
    ),
    (
        "finance.view_profit",
        "View profit",
        "finance",
        "Read gross/net profit metrics",
    ),
    (
        "finance.view_reports",
        "View financial reports",
        "finance",
        "Access financial and sales summary reports",
    ),
    (
        "admin.settings",
        "Admin settings",
        "admin",
        "Change administrative platform settings",
    ),
    (
        "users.manage",
        "Manage users & memberships",
        "admin",
        "Assign users, roles, and branch scopes",
    ),
    (
        "audit.view",
        "View audit logs",
        "security",
        "Read tenant-scoped audit trail",
    ),
];

fn role_specs() -> Vec<(&'static str, &'static str, &'static str, Vec<&'static str>)> {
    let all: Vec<&'static str> = PERMS.iter().map(|p| p.0).collect();
    vec![
        ("owner", "Owner", "Full access across all owned organizations, companies, branches, and financials.", all.clone()),
        ("administrator", "Administrator", "Platform and organization administrator with settings, user management, and audit access.", all),
        ("manager", "Manager", "Branch/company operations manager with catalog, inventory, purchasing, profile, and financial visibility (no admin settings).", vec![
            "company.view","branch.view","warehouse.view","profile.view","profile.manage","category.view","category.manage",
            "catalog.view","catalog.manage","inventory.view","inventory.manage","purchasing.view","purchasing.manage",
            "pos.sell","pos.refund","pos.refund.approve","pos.void_after_prep","tables.manage","kitchen.view","kitchen.manage",
            "recipes.manage","intelligence.view","finance.view_cost","finance.view_margin","finance.view_profit","finance.view_reports","audit.view"
        ]),
        ("cashier", "Cashier", "POS operator restricted to assigned branch; NO access to purchase prices, cost, margin, profit, purchasing, reports, or admin settings.", vec![
            "branch.view","profile.view","category.view","catalog.view","inventory.view","pos.sell","pos.refund"
        ]),
        ("accountant", "Accountant", "Financial reconciliation, cost/margin/profit reporting, purchasing read, and audit trail access.", vec![
            "company.view","branch.view","catalog.view","inventory.view","purchasing.view",
            "intelligence.view","finance.view_cost","finance.view_margin","finance.view_profit","finance.view_reports","audit.view"
        ]),
        ("warehouse_manager", "Warehouse Manager", "Warehouse operations, purchasing receipts, and stock cost visibility for assigned branches.", vec![
            "branch.view","warehouse.view","warehouse.manage","category.view","catalog.view",
            "inventory.view","inventory.manage","purchasing.view","purchasing.manage","finance.view_cost"
        ]),
        ("waiter", "Waiter", "Dining room table and order handling without financial or admin access.", vec![
            "branch.view","profile.view","category.view","catalog.view","inventory.view","pos.sell","tables.manage"
        ]),
        ("kitchen_staff", "Kitchen Staff", "Kitchen preparation queue only; no pricing, payments, or customer data.", vec![
            "branch.view","profile.view","catalog.view","inventory.view","kitchen.view","kitchen.manage"
        ]),
    ]
}

async fn upsert_user(
    tx: &mut Transaction<'_, Postgres>,
    email: &str,
    full_name: &str,
    password: &str,
    lang: &str,
) -> anyhow::Result<Uuid> {
    let lower = email.to_ascii_lowercase();
    if let Some((id, existing_hash)) = sqlx::query_as::<_, (Uuid, String)>(
        "SELECT id, password FROM mise_users WHERE lower(email)=$1 LIMIT 1",
    )
    .bind(&lower)
    .fetch_optional(&mut **tx)
    .await?
    {
        if !verify_password_django(password, &existing_hash) {
            let new_hash = hash_password_django_pbkdf2(password)?;
            sqlx::query("UPDATE mise_users SET password=$1, updated_at=$2 WHERE id=$3")
                .bind(&new_hash)
                .bind(Utc::now())
                .bind(id)
                .execute(&mut **tx)
                .await?;
        }
        return Ok(id);
    }
    let id = Uuid::new_v4();
    let now = Utc::now();
    let hash = hash_password_django_pbkdf2(password)?;
    sqlx::query(
        "INSERT INTO mise_users (id, password, last_login, is_superuser, is_staff, is_active, created_at, updated_at, email, full_name, preferred_language)
         VALUES ($1,$2,NULL,false,false,true,$3,$3,$4,$5,$6)",
    )
    .bind(id).bind(&hash).bind(now).bind(&lower).bind(full_name).bind(lang)
    .execute(&mut **tx).await?;
    Ok(id)
}

async fn get_or_create_org(
    tx: &mut Transaction<'_, Postgres>,
    slug: &str,
    name: &str,
    owner_id: Uuid,
    lang: &str,
) -> anyhow::Result<Uuid> {
    if let Some(id) =
        sqlx::query_scalar::<_, Uuid>("SELECT id FROM mise_organizations WHERE slug=$1")
            .bind(slug)
            .fetch_optional(&mut **tx)
            .await?
    {
        return Ok(id);
    }
    let id = Uuid::new_v4();
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO mise_organizations (id, created_at, updated_at, name, slug, default_currency, default_language, is_active, owner_id)
         VALUES ($1,$2,$2,$3,$4,'AZN',$5,true,$6)",
    ).bind(id).bind(now).bind(name).bind(slug).bind(lang).bind(owner_id).execute(&mut **tx).await?;
    Ok(id)
}

async fn get_or_create_company(
    tx: &mut Transaction<'_, Postgres>,
    org_id: Uuid,
    code: &str,
    name: &str,
    legal: &str,
) -> anyhow::Result<Uuid> {
    if let Some(id) = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM mise_companies WHERE organization_id=$1 AND code=$2",
    )
    .bind(org_id)
    .bind(code)
    .fetch_optional(&mut **tx)
    .await?
    {
        return Ok(id);
    }
    let id = Uuid::new_v4();
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO mise_companies (id, created_at, updated_at, organization_id, code, name, legal_name, tax_id, currency, timezone, is_active)
         VALUES ($1,$2,$2,$3,$4,$5,$6,'','AZN','Asia/Baku',true)",
    ).bind(id).bind(now).bind(org_id).bind(code).bind(name).bind(legal).execute(&mut **tx).await?;
    Ok(id)
}

async fn get_or_create_branch(
    tx: &mut Transaction<'_, Postgres>,
    org_id: Uuid,
    comp_id: Uuid,
    code: &str,
    name: &str,
    addr: &str,
) -> anyhow::Result<Uuid> {
    if let Some(id) = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM mise_branches WHERE company_id=$1 AND code=$2",
    )
    .bind(comp_id)
    .bind(code)
    .fetch_optional(&mut **tx)
    .await?
    {
        return Ok(id);
    }
    let id = Uuid::new_v4();
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO mise_branches (id, created_at, updated_at, organization_id, company_id, code, name, address, phone, is_active)
         VALUES ($1,$2,$2,$3,$4,$5,$6,$7,'',true)",
    ).bind(id).bind(now).bind(org_id).bind(comp_id).bind(code).bind(name).bind(addr).execute(&mut **tx).await?;
    Ok(id)
}

async fn get_or_create_wh(
    tx: &mut Transaction<'_, Postgres>,
    org_id: Uuid,
    comp_id: Uuid,
    branch_id: Uuid,
    code: &str,
    name: &str,
    is_default: bool,
) -> anyhow::Result<Uuid> {
    if let Some(id) = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM mise_warehouses WHERE company_id=$1 AND code=$2",
    )
    .bind(comp_id)
    .bind(code)
    .fetch_optional(&mut **tx)
    .await?
    {
        return Ok(id);
    }
    let id = Uuid::new_v4();
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO mise_warehouses (id, created_at, updated_at, organization_id, company_id, branch_id, code, name, is_default, is_active)
         VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,true)",
    ).bind(id).bind(now).bind(org_id).bind(comp_id).bind(branch_id).bind(code).bind(name).bind(is_default).execute(&mut **tx).await?;
    Ok(id)
}

async fn ensure_profile(
    tx: &mut Transaction<'_, Postgres>,
    org_id: Uuid,
    comp_id: Uuid,
    branch_id: Uuid,
    template_code: &str,
    mode: &str,
) -> anyhow::Result<()> {
    let exists: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM mise_business_profiles WHERE branch_id=$1")
            .bind(branch_id)
            .fetch_optional(&mut **tx)
            .await?;
    if exists.is_some() {
        return Ok(());
    }
    let tmpl = find_template(template_code).context("unknown template")?;
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO mise_business_profiles
         (id, created_at, updated_at, organization_id, company_id, branch_id, mode, enabled_modes, template_code, feature_flags, catalog_attribute_schema, receipt_settings, updated_by_id)
         VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,$10,'{\"show_tax_line\":false,\"currency\":\"AZN\"}'::jsonb,NULL)",
    ).bind(Uuid::new_v4()).bind(now).bind(org_id).bind(comp_id).bind(branch_id).bind(mode)
     .bind(&tmpl["enabled_modes"]).bind(template_code).bind(&tmpl["feature_flags"]).bind(&tmpl["attributes"])
     .execute(&mut **tx).await?;
    if let Some(cats) = tmpl.get("default_categories").and_then(|v| v.as_array()) {
        for (idx, cat) in cats.iter().enumerate() {
            let ccode = cat["code"].as_str().unwrap_or("cat");
            sqlx::query(
                "INSERT INTO mise_category_configs
                 (id, created_at, updated_at, organization_id, company_id, branch_id, code, name_i18n, applies_to_mode, attribute_definitions, sort_order, is_active)
                 VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,$10,true)
                 ON CONFLICT DO NOTHING",
            ).bind(Uuid::new_v4()).bind(now).bind(org_id).bind(comp_id).bind(branch_id).bind(ccode)
             .bind(&cat["name_i18n"]).bind(mode).bind(&tmpl["attributes"]).bind(((idx + 1) * 10) as i32)
             .execute(&mut **tx).await?;
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn upsert_membership(
    tx: &mut Transaction<'_, Postgres>,
    user_id: Uuid,
    org_id: Uuid,
    role_id: Uuid,
    all_companies: bool,
    all_branches: bool,
    company_ids: &[Uuid],
    branch_ids: &[Uuid],
) -> anyhow::Result<Uuid> {
    let mid = if let Some(existing) = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM mise_memberships WHERE user_id=$1 AND organization_id=$2 AND role_id=$3",
    )
    .bind(user_id)
    .bind(org_id)
    .bind(role_id)
    .fetch_optional(&mut **tx)
    .await?
    {
        sqlx::query("UPDATE mise_memberships SET all_companies=$1, all_branches=$2, is_active=true, updated_at=$3 WHERE id=$4")
            .bind(all_companies).bind(all_branches).bind(Utc::now()).bind(existing).execute(&mut **tx).await?;
        existing
    } else {
        let id = Uuid::new_v4();
        let now = Utc::now();
        sqlx::query(
            "INSERT INTO mise_memberships (id, created_at, updated_at, user_id, organization_id, role_id, all_companies, all_branches, is_active)
             VALUES ($1,$2,$2,$3,$4,$5,$6,$7,true)",
        ).bind(id).bind(now).bind(user_id).bind(org_id).bind(role_id).bind(all_companies).bind(all_branches).execute(&mut **tx).await?;
        id
    };
    sqlx::query("DELETE FROM mise_memberships_companies WHERE membership_id=$1")
        .bind(mid)
        .execute(&mut **tx)
        .await?;
    for cid in company_ids {
        sqlx::query("INSERT INTO mise_memberships_companies (membership_id, company_id) VALUES ($1,$2) ON CONFLICT DO NOTHING")
            .bind(mid).bind(cid).execute(&mut **tx).await?;
    }
    sqlx::query("DELETE FROM mise_memberships_branches WHERE membership_id=$1")
        .bind(mid)
        .execute(&mut **tx)
        .await?;
    for bid in branch_ids {
        sqlx::query("INSERT INTO mise_memberships_branches (membership_id, branch_id) VALUES ($1,$2) ON CONFLICT DO NOTHING")
            .bind(mid).bind(bid).execute(&mut **tx).await?;
    }
    Ok(mid)
}

async fn seed_demo(pool: &PgPool) -> anyhow::Result<()> {
    let owner_pw =
        env::var("MISE_DEMO_OWNER_PASSWORD").context("MISE_DEMO_OWNER_PASSWORD required")?;
    let manager_pw =
        env::var("MISE_DEMO_MANAGER_PASSWORD").context("MISE_DEMO_MANAGER_PASSWORD required")?;
    let cashier_pw =
        env::var("MISE_DEMO_CASHIER_PASSWORD").context("MISE_DEMO_CASHIER_PASSWORD required")?;
    let accountant_pw =
        env::var("MISE_DEMO_ACCOUNTANT_PASSWORD").unwrap_or_else(|_| manager_pw.clone());
    let other_pw = env::var("MISE_DEMO_OTHER_ORG_PASSWORD")
        .context("MISE_DEMO_OTHER_ORG_PASSWORD required")?;

    let mut tx = pool.begin().await?;
    let now = Utc::now();
    let mut perm_ids: HashMap<&str, Uuid> = HashMap::new();
    for (code, name, cat, desc) in PERMS {
        if let Some(id) =
            sqlx::query_scalar::<_, Uuid>("SELECT id FROM mise_permissions WHERE code=$1")
                .bind(*code)
                .fetch_optional(&mut *tx)
                .await?
        {
            sqlx::query(
                "UPDATE mise_permissions SET name=$1, category=$2, description=$3, updated_at=$4 WHERE id=$5",
            )
            .bind(*name)
            .bind(*cat)
            .bind(*desc)
            .bind(now)
            .bind(id)
            .execute(&mut *tx)
            .await?;
            perm_ids.insert(*code, id);
        } else {
            let id = Uuid::new_v4();
            sqlx::query("INSERT INTO mise_permissions (id, created_at, updated_at, code, name, category, description) VALUES ($1,$2,$2,$3,$4,$5,$6)")
                .bind(id).bind(now).bind(*code).bind(*name).bind(*cat).bind(*desc).execute(&mut *tx).await?;
            perm_ids.insert(*code, id);
        }
    }

    let mut role_ids: HashMap<&str, Uuid> = HashMap::new();
    for (code, name, desc, p_codes) in role_specs() {
        let rid = if let Some(id) =
            sqlx::query_scalar::<_, Uuid>("SELECT id FROM mise_roles WHERE code=$1")
                .bind(code)
                .fetch_optional(&mut *tx)
                .await?
        {
            sqlx::query(
                "UPDATE mise_roles SET name=$1, description=$2, is_system=true WHERE id=$3",
            )
            .bind(name)
            .bind(desc)
            .bind(id)
            .execute(&mut *tx)
            .await?;
            id
        } else {
            let id = Uuid::new_v4();
            sqlx::query("INSERT INTO mise_roles (id, created_at, updated_at, code, name, description, is_system) VALUES ($1,$2,$2,$3,$4,$5,true)")
                .bind(id).bind(now).bind(code).bind(name).bind(desc).execute(&mut *tx).await?;
            id
        };
        sqlx::query("DELETE FROM mise_roles_permissions WHERE role_id=$1")
            .bind(rid)
            .execute(&mut *tx)
            .await?;
        for pc in p_codes {
            sqlx::query("INSERT INTO mise_roles_permissions (role_id, permission_id) VALUES ($1,$2) ON CONFLICT DO NOTHING")
                .bind(rid).bind(perm_ids[pc]).execute(&mut *tx).await?;
        }
        role_ids.insert(code, rid);
    }

    let owner = upsert_user(&mut tx, "owner@mise.az", "Анар Алиев", &owner_pw, "ru").await?;
    let manager = upsert_user(
        &mut tx,
        "manager@mise.az",
        "Лейла Мамедова",
        &manager_pw,
        "ru",
    )
    .await?;
    let cashier = upsert_user(
        &mut tx,
        "cashier@mise.az",
        "Эльчин Гасанов",
        &cashier_pw,
        "ru",
    )
    .await?;
    let accountant = upsert_user(
        &mut tx,
        "accountant@mise.az",
        "Наргиз Гусейнова",
        &accountant_pw,
        "az",
    )
    .await?;
    let other_owner = upsert_user(
        &mut tx,
        "other@caspian.az",
        "Рашад Керимов",
        &other_pw,
        "az",
    )
    .await?;

    let org_mise = get_or_create_org(&mut tx, "mise-holding", "Mise Holding", owner, "ru").await?;
    let c_ret = get_or_create_company(
        &mut tx,
        org_mise,
        "MISE-RET",
        "Mise Retail Group",
        "Mise Retail MMC",
    )
    .await?;
    let c_hosp = get_or_create_company(
        &mut tx,
        org_mise,
        "MISE-HOSP",
        "Mise Hospitality",
        "Mise Hospitality MMC",
    )
    .await?;
    let c_srv = get_or_create_company(
        &mut tx,
        org_mise,
        "MISE-SRV",
        "Mise Studio",
        "Mise Studio MMC",
    )
    .await?;

    let b_ret_main = get_or_create_branch(
        &mut tx,
        org_mise,
        c_ret,
        "RET-MAIN",
        "Флагманский магазин",
        "Баку, пр. Нефтяников, 12",
    )
    .await?;
    let b_ret_tire = get_or_create_branch(
        &mut tx,
        org_mise,
        c_ret,
        "RET-TIRE",
        "Шинный центр Баку",
        "Баку, ул. Бабека, 48",
    )
    .await?;
    let b_cafe = get_or_create_branch(
        &mut tx,
        org_mise,
        c_hosp,
        "HOSP-CAFE",
        "Кофейня Низами",
        "Баку, ул. Низами, 74",
    )
    .await?;
    let b_srv = get_or_create_branch(
        &mut tx,
        org_mise,
        c_srv,
        "SRV-MAIN",
        "Сервис-центр",
        "Баку, ул. Азадлыг, 29",
    )
    .await?;

    get_or_create_wh(
        &mut tx,
        org_mise,
        c_ret,
        b_ret_main,
        "WH-RET-1",
        "Основной склад магазина",
        true,
    )
    .await?;
    get_or_create_wh(
        &mut tx,
        org_mise,
        c_ret,
        b_ret_tire,
        "WH-TIRE-1",
        "Склад шин",
        true,
    )
    .await?;
    get_or_create_wh(
        &mut tx,
        org_mise,
        c_hosp,
        b_cafe,
        "WH-CAFE-1",
        "Склад кухни и бара",
        true,
    )
    .await?;
    get_or_create_wh(
        &mut tx,
        org_mise,
        c_srv,
        b_srv,
        "WH-SRV-1",
        "Склад запчастей сервиса",
        true,
    )
    .await?;

    ensure_profile(&mut tx, org_mise, c_ret, b_ret_main, "clothing", "retail").await?;
    ensure_profile(&mut tx, org_mise, c_ret, b_ret_tire, "tire_shop", "hybrid").await?;
    ensure_profile(&mut tx, org_mise, c_hosp, b_cafe, "cafe", "restaurant").await?;
    ensure_profile(
        &mut tx,
        org_mise,
        c_srv,
        b_srv,
        "repair_service",
        "services",
    )
    .await?;

    upsert_membership(
        &mut tx,
        owner,
        org_mise,
        role_ids["owner"],
        true,
        true,
        &[],
        &[],
    )
    .await?;
    upsert_membership(
        &mut tx,
        manager,
        org_mise,
        role_ids["manager"],
        false,
        true,
        &[c_ret],
        &[],
    )
    .await?;
    if let Some(pos_hyb_id) = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM mise_branches WHERE company_id=$1 AND code='POS-HYB' LIMIT 1",
    )
    .bind(c_ret)
    .fetch_optional(&mut *tx)
    .await?
    {
        upsert_membership(
            &mut tx,
            cashier,
            org_mise,
            role_ids["cashier"],
            false,
            false,
            &[c_ret],
            &[b_ret_main, pos_hyb_id],
        )
        .await?;
    } else {
        upsert_membership(
            &mut tx,
            cashier,
            org_mise,
            role_ids["cashier"],
            false,
            false,
            &[c_ret],
            &[b_ret_main],
        )
        .await?;
    }
    upsert_membership(
        &mut tx,
        accountant,
        org_mise,
        role_ids["accountant"],
        true,
        true,
        &[],
        &[],
    )
    .await?;

    let org_casp = get_or_create_org(
        &mut tx,
        "caspian-motors",
        "Caspian Motors",
        other_owner,
        "az",
    )
    .await?;
    let c_casp = get_or_create_company(
        &mut tx,
        org_casp,
        "CASP-AUTO",
        "Caspian Auto LLC",
        "Caspian Auto MMC",
    )
    .await?;
    let b_casp = get_or_create_branch(
        &mut tx,
        org_casp,
        c_casp,
        "CASP-01",
        "Салон Гянджа",
        "Гянджа, пр. Гейдара Алиева, 10",
    )
    .await?;
    get_or_create_wh(
        &mut tx,
        org_casp,
        c_casp,
        b_casp,
        "WH-CASP-1",
        "Склад автозапчастей",
        true,
    )
    .await?;
    ensure_profile(&mut tx, org_casp, c_casp, b_casp, "auto_parts", "retail").await?;
    upsert_membership(
        &mut tx,
        other_owner,
        org_casp,
        role_ids["owner"],
        true,
        true,
        &[],
        &[],
    )
    .await?;

    tx.commit().await?;

    let has_seed_log: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM mise_audit_logs WHERE organization_id=$1 AND action='seed.completed')",
    ).bind(org_mise).fetch_one(pool).await?;
    if !has_seed_log {
        let _ = record_audit_event(
            pool,
            "seed.completed",
            "organization",
            &org_mise.to_string(),
            None,
            "system@mise.local",
            Some(org_mise),
            None,
            None,
            json!({"seed": "mise-admin seed-demo"}),
        )
        .await;
    }

    let p_cnt: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mise_permissions")
        .fetch_one(pool)
        .await?;
    let r_cnt: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mise_roles")
        .fetch_one(pool)
        .await?;
    let o_cnt: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mise_organizations")
        .fetch_one(pool)
        .await?;
    let c_cnt: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mise_companies")
        .fetch_one(pool)
        .await?;
    let b_cnt: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mise_branches")
        .fetch_one(pool)
        .await?;
    let u_cnt: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mise_users")
        .fetch_one(pool)
        .await?;
    println!("Mise demo seed complete: perms={p_cnt}, roles={r_cnt}, orgs={o_cnt}, companies={c_cnt}, branches={b_cnt}, users={u_cnt}");
    Ok(())
}

// ---------- Catalog Seed Helpers ----------

#[allow(clippy::too_many_arguments)]
async fn ensure_uom(
    tx: &mut Transaction<'_, Postgres>,
    oid: Uuid,
    cid: Uuid,
    code: &str,
    ru: &str,
    az: &str,
    en: &str,
    sym: &str,
    prec: i16,
) -> anyhow::Result<Uuid> {
    if let Some(id) =
        sqlx::query_scalar::<_, Uuid>("SELECT id FROM mise_uoms WHERE company_id=$1 AND code=$2")
            .bind(cid)
            .bind(code)
            .fetch_optional(&mut **tx)
            .await?
    {
        return Ok(id);
    }
    let id = Uuid::new_v4();
    let now = Utc::now();
    sqlx::query("INSERT INTO mise_uoms (id, created_at, updated_at, organization_id, company_id, code, name_i18n, symbol, \"precision\", is_active) VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,true)")
        .bind(id).bind(now).bind(oid).bind(cid).bind(code).bind(json!({"ru": ru, "az": az, "en": en})).bind(sym).bind(prec).execute(&mut **tx).await?;
    Ok(id)
}

async fn ensure_brand(
    tx: &mut Transaction<'_, Postgres>,
    oid: Uuid,
    cid: Uuid,
    code: &str,
    name: &str,
    desc: &str,
) -> anyhow::Result<Uuid> {
    if let Some(id) =
        sqlx::query_scalar::<_, Uuid>("SELECT id FROM mise_brands WHERE company_id=$1 AND code=$2")
            .bind(cid)
            .bind(code)
            .fetch_optional(&mut **tx)
            .await?
    {
        return Ok(id);
    }
    let id = Uuid::new_v4();
    let now = Utc::now();
    sqlx::query("INSERT INTO mise_brands (id, created_at, updated_at, organization_id, company_id, code, name, description, is_active) VALUES ($1,$2,$2,$3,$4,$5,$6,$7,true)")
        .bind(id).bind(now).bind(oid).bind(cid).bind(code).bind(name).bind(desc).execute(&mut **tx).await?;
    Ok(id)
}

#[allow(clippy::too_many_arguments)]
async fn ensure_cat(
    tx: &mut Transaction<'_, Postgres>,
    oid: Uuid,
    cid: Uuid,
    code: &str,
    ru: &str,
    az: &str,
    en: &str,
    mode: &str,
    parent: Option<Uuid>,
    sort: i32,
) -> anyhow::Result<Uuid> {
    if let Some(id) = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM mise_catalog_categories WHERE company_id=$1 AND code=$2",
    )
    .bind(cid)
    .bind(code)
    .fetch_optional(&mut **tx)
    .await?
    {
        return Ok(id);
    }
    let id = Uuid::new_v4();
    let now = Utc::now();
    sqlx::query("INSERT INTO mise_catalog_categories (id, created_at, updated_at, organization_id, company_id, parent_id, code, name_i18n, applies_to_mode, sort_order, is_active) VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,true)")
        .bind(id).bind(now).bind(oid).bind(cid).bind(parent).bind(code).bind(json!({"ru": ru, "az": az, "en": en})).bind(mode).bind(sort).execute(&mut **tx).await?;
    Ok(id)
}

#[allow(clippy::too_many_arguments)]
async fn ensure_attr(
    tx: &mut Transaction<'_, Postgres>,
    oid: Uuid,
    cid: Uuid,
    code: &str,
    ru: &str,
    az: &str,
    en: &str,
    dt: &str,
    unit: &str,
    opts: Value,
    rules: Value,
    is_axis: bool,
    is_batch: bool,
    sort: i32,
) -> anyhow::Result<Uuid> {
    if let Some(id) = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM mise_attribute_definitions WHERE company_id=$1 AND code=$2",
    )
    .bind(cid)
    .bind(code)
    .fetch_optional(&mut **tx)
    .await?
    {
        return Ok(id);
    }
    let id = Uuid::new_v4();
    let now = Utc::now();
    sqlx::query("INSERT INTO mise_attribute_definitions (id, created_at, updated_at, organization_id, company_id, code, name_i18n, data_type, unit_label, options, validation_rules, is_variant_axis, is_batch_level, sort_order, is_active) VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,true)")
        .bind(id).bind(now).bind(oid).bind(cid).bind(code).bind(json!({"ru": ru, "az": az, "en": en})).bind(dt).bind(unit).bind(opts).bind(rules).bind(is_axis).bind(is_batch).bind(sort).execute(&mut **tx).await?;
    Ok(id)
}

#[allow(clippy::too_many_arguments)]
async fn ensure_product(
    tx: &mut Transaction<'_, Postgres>,
    oid: Uuid,
    cid: Uuid,
    sku: &str,
    name: &str,
    ptype: &str,
    cat: Option<Uuid>,
    brand: Option<Uuid>,
    uom: Uuid,
    buy: &str,
    sell: &str,
    min_p: &str,
    min_s: &str,
    track_exp: bool,
    barcode: &str,
) -> anyhow::Result<(Uuid, Uuid)> {
    let pid = if let Some(id) =
        sqlx::query_scalar::<_, Uuid>("SELECT id FROM mise_products WHERE company_id=$1 AND sku=$2")
            .bind(cid)
            .bind(sku)
            .fetch_optional(&mut **tx)
            .await?
    {
        id
    } else {
        let id = Uuid::new_v4();
        let now = Utc::now();
        let track = ptype != "service";
        sqlx::query(
            "INSERT INTO mise_products (id, created_at, updated_at, organization_id, company_id, name, name_i18n, sku, product_type, category_id, brand_id, base_uom_id, purchase_price, retail_price, min_price, track_inventory, track_batches, track_expiry, min_stock_qty, description, extension_metadata, is_archived, is_active)
             VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$15,$16,$17,'','{}'::jsonb,false,true)",
        ).bind(id).bind(now).bind(oid).bind(cid).bind(name).bind(json!({"ru": name, "az": name, "en": name}))
         .bind(sku).bind(ptype).bind(cat).bind(brand).bind(uom)
         .bind(buy.parse::<Decimal>()?).bind(sell.parse::<Decimal>()?).bind(min_p.parse::<Decimal>()?)
         .bind(track).bind(track_exp).bind(min_s.parse::<Decimal>()?).execute(&mut **tx).await?;
        id
    };
    let vid = if let Some(id) = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM mise_product_variants WHERE company_id=$1 AND sku=$2",
    )
    .bind(cid)
    .bind(sku)
    .fetch_optional(&mut **tx)
    .await?
    {
        id
    } else {
        let id = Uuid::new_v4();
        let now = Utc::now();
        sqlx::query("INSERT INTO mise_product_variants (id, created_at, updated_at, organization_id, company_id, product_id, name, sku, is_default, is_archived, is_active) VALUES ($1,$2,$2,$3,$4,$5,$6,$7,true,false,true)")
            .bind(id).bind(now).bind(oid).bind(cid).bind(pid).bind(name).bind(sku).execute(&mut **tx).await?;
        id
    };
    if !barcode.is_empty() {
        let bc_type = if barcode.len() == 13 && barcode.chars().all(|c| c.is_ascii_digit()) {
            "ean13"
        } else {
            "internal"
        };
        sqlx::query("INSERT INTO mise_barcodes (id, created_at, updated_at, organization_id, company_id, product_id, variant_id, code, barcode_type, is_primary, is_active) VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,true,true) ON CONFLICT (company_id, code) DO NOTHING")
            .bind(Uuid::new_v4()).bind(Utc::now()).bind(oid).bind(cid).bind(pid).bind(vid).bind(barcode).bind(bc_type).execute(&mut **tx).await?;
    }
    Ok((pid, vid))
}

#[allow(clippy::too_many_arguments)]
async fn ensure_variant(
    tx: &mut Transaction<'_, Postgres>,
    oid: Uuid,
    cid: Uuid,
    pid: Uuid,
    sku: &str,
    name: &str,
    buy: Option<&str>,
    sell: Option<&str>,
    barcode: &str,
) -> anyhow::Result<Uuid> {
    let vid = if let Some(id) = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM mise_product_variants WHERE company_id=$1 AND sku=$2",
    )
    .bind(cid)
    .bind(sku)
    .fetch_optional(&mut **tx)
    .await?
    {
        id
    } else {
        let id = Uuid::new_v4();
        let bp = buy.map(|s| s.parse::<Decimal>()).transpose()?;
        let sp = sell.map(|s| s.parse::<Decimal>()).transpose()?;
        sqlx::query("INSERT INTO mise_product_variants (id, created_at, updated_at, organization_id, company_id, product_id, name, sku, purchase_price, retail_price, is_default, is_archived, is_active) VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,false,false,true)")
            .bind(id).bind(Utc::now()).bind(oid).bind(cid).bind(pid).bind(name).bind(sku).bind(bp).bind(sp).execute(&mut **tx).await?;
        id
    };
    if !barcode.is_empty() {
        sqlx::query("INSERT INTO mise_barcodes (id, created_at, updated_at, organization_id, company_id, product_id, variant_id, code, barcode_type, is_primary, is_active) VALUES ($1,$2,$2,$3,$4,$5,$6,$7,'ean13',true,true) ON CONFLICT (company_id, code) DO NOTHING")
            .bind(Uuid::new_v4()).bind(Utc::now()).bind(oid).bind(cid).bind(pid).bind(vid).bind(barcode).execute(&mut **tx).await?;
    }
    Ok(vid)
}

#[allow(clippy::too_many_arguments)]
async fn ensure_supplier(
    tx: &mut Transaction<'_, Postgres>,
    oid: Uuid,
    cid: Uuid,
    code: &str,
    name: &str,
    phone: &str,
    email: &str,
    contact: &str,
    terms: i16,
) -> anyhow::Result<Uuid> {
    let sid = if let Some(id) = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM mise_suppliers WHERE company_id=$1 AND code=$2",
    )
    .bind(cid)
    .bind(code)
    .fetch_optional(&mut **tx)
    .await?
    {
        id
    } else {
        let id = Uuid::new_v4();
        let now = Utc::now();
        sqlx::query("INSERT INTO mise_suppliers (id, created_at, updated_at, organization_id, company_id, code, name, legal_name, tax_id, phone, email, address, payment_terms_days, notes, is_active) VALUES ($1,$2,$2,$3,$4,$5,$6,$7,'',$8,$9,'Bakı, Azərbaycan',$10,'',true)")
            .bind(id).bind(now).bind(oid).bind(cid).bind(code).bind(name).bind(format!("{name} MMC")).bind(phone).bind(email).bind(terms).execute(&mut **tx).await?;
        id
    };
    let has_c: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM mise_supplier_contacts WHERE supplier_id=$1 AND full_name=$2)",
    )
    .bind(sid)
    .bind(contact)
    .fetch_one(&mut **tx)
    .await?;
    if !has_c {
        sqlx::query("INSERT INTO mise_supplier_contacts (id, created_at, updated_at, organization_id, company_id, supplier_id, full_name, role_title, phone, email, is_primary) VALUES ($1,$2,$2,$3,$4,$5,$6,'Sales Manager',$7,$8,true)")
            .bind(Uuid::new_v4()).bind(Utc::now()).bind(oid).bind(cid).bind(sid).bind(contact).bind(phone).bind(email).execute(&mut **tx).await?;
    }
    Ok(sid)
}

type SeedPoItem<'a> = (
    Uuid,
    Uuid,
    &'a str,
    &'a str,
    &'a str,
    &'a str,
    Option<NaiveDate>,
);

#[allow(clippy::too_many_arguments)]
async fn post_demo_po_grn(
    tx: &mut Transaction<'_, Postgres>,
    oid: Uuid,
    cid: Uuid,
    bid: Uuid,
    wh_id: Uuid,
    sup_id: Uuid,
    actor_id: Option<Uuid>,
    po_num: &str,
    grn_num: &str,
    received_at: chrono::DateTime<Utc>,
    items: Vec<SeedPoItem<'_>>, // (pid, vid, ord_qty, rec_qty, cost, lot, exp)
) -> anyhow::Result<()> {
    let po_id = if let Some(id) = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM mise_purchase_orders WHERE company_id=$1 AND number=$2",
    )
    .bind(cid)
    .bind(po_num)
    .fetch_optional(&mut **tx)
    .await?
    {
        id
    } else {
        let id = Uuid::new_v4();
        let mut sub = ZERO;
        sqlx::query("INSERT INTO mise_purchase_orders (id, created_at, updated_at, organization_id, company_id, branch_id, warehouse_id, supplier_id, number, status, currency, expected_date, subtotal_amount, notes, ordered_at, created_by_id) VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,'ordered','AZN',$9,0,'',$2,$10)")
            .bind(id).bind(received_at).bind(oid).bind(cid).bind(bid).bind(wh_id).bind(sup_id).bind(po_num).bind(received_at.date_naive() + Duration::days(3)).bind(actor_id).execute(&mut **tx).await?;
        for (pid, vid, oq, _, cost, _, _) in &items {
            let oq_d = q4(oq.parse()?);
            let c_d = q4(cost.parse()?);
            let lt = q4(oq_d * c_d);
            let uom_id: Uuid =
                sqlx::query_scalar("SELECT base_uom_id FROM mise_products WHERE id=$1")
                    .bind(pid)
                    .fetch_one(&mut **tx)
                    .await?;
            sqlx::query("INSERT INTO mise_purchase_order_lines (id, created_at, updated_at, purchase_order_id, product_id, variant_id, uom_id, ordered_qty, received_qty, unit_price, line_total) VALUES ($1,$2,$2,$3,$4,$5,$6,$7,0,$8,$9)")
                .bind(Uuid::new_v4()).bind(received_at).bind(id).bind(pid).bind(vid).bind(uom_id).bind(oq_d).bind(c_d).bind(lt).execute(&mut **tx).await?;
            sub = q4(sub + lt);
        }
        sqlx::query("UPDATE mise_purchase_orders SET subtotal_amount=$1 WHERE id=$2")
            .bind(sub)
            .bind(id)
            .execute(&mut **tx)
            .await?;
        id
    };
    let exists_grn: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM mise_goods_receipts WHERE company_id=$1 AND number=$2")
            .bind(cid)
            .bind(grn_num)
            .fetch_optional(&mut **tx)
            .await?;
    if exists_grn.is_some() {
        return Ok(());
    }

    let loc_id = get_default_location_tx(tx, wh_id, "main").await?;
    let loc = load_location_ctx_tx(tx, loc_id).await?;
    let grn_id = Uuid::new_v4();
    let now = Utc::now();
    sqlx::query("INSERT INTO mise_goods_receipts (id, created_at, updated_at, organization_id, company_id, branch_id, warehouse_id, location_id, supplier_id, purchase_order_id, number, status, idempotency_key, total_amount, received_at, posted_at, notes, created_by_id, posted_by_id) VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,$10,'posted',$11,0,$12,$2,'',$13,$13)")
        .bind(grn_id).bind(now).bind(oid).bind(cid).bind(bid).bind(wh_id).bind(loc_id).bind(sup_id).bind(po_id).bind(grn_num).bind(format!("seed:{grn_num}")).bind(received_at).bind(actor_id).execute(&mut **tx).await?;

    let mut total = ZERO;
    let mut partial = false;
    for (pid, vid, oq, rq, cost, lot, exp) in items {
        let oq_d = q4(oq.parse()?);
        let rq_d = q4(rq.parse()?);
        let c_d = q4(cost.parse()?);
        if rq_d < oq_d {
            partial = true;
        }
        let lt = q4(rq_d * c_d);
        let glid = Uuid::new_v4();
        let pol_id: Option<Uuid> = sqlx::query_scalar("SELECT id FROM mise_purchase_order_lines WHERE purchase_order_id=$1 AND variant_id=$2 LIMIT 1").bind(po_id).bind(vid).fetch_optional(&mut **tx).await?;
        let (_, batch_id, _, _) = receive_stock_tx(
            tx,
            &loc,
            pid,
            vid,
            rq_d,
            c_d,
            "receipt",
            lot,
            exp,
            Some(received_at),
            Some(sup_id),
            "goods_receipt",
            &grn_id.to_string(),
            grn_num,
            &format!("grn:{grn_id}:{glid}"),
            &format!("Seed {grn_num}"),
            actor_id,
        )
        .await?;
        sqlx::query("INSERT INTO mise_goods_receipt_lines (id, created_at, updated_at, goods_receipt_id, purchase_order_line_id, product_id, variant_id, qty, unit_cost, line_total, batch_number, expiry_date, stock_batch_id) VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)")
            .bind(glid).bind(now).bind(grn_id).bind(pol_id).bind(pid).bind(vid).bind(rq_d).bind(c_d).bind(lt).bind(lot).bind(exp).bind(batch_id).execute(&mut **tx).await?;
        if let Some(pid_l) = pol_id {
            sqlx::query("UPDATE mise_purchase_order_lines SET received_qty=$1 WHERE id=$2")
                .bind(rq_d)
                .bind(pid_l)
                .execute(&mut **tx)
                .await?;
        }
        total = q4(total + lt);
    }
    sqlx::query("UPDATE mise_goods_receipts SET total_amount=$1 WHERE id=$2")
        .bind(total)
        .bind(grn_id)
        .execute(&mut **tx)
        .await?;
    sqlx::query("UPDATE mise_purchase_orders SET status=$1 WHERE id=$2")
        .bind(if partial {
            "partially_received"
        } else {
            "received"
        })
        .bind(po_id)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn seed_catalog(pool: &PgPool) -> anyhow::Result<()> {
    let mut tx = pool.begin().await?;
    let Some((c_ret, o_mise)): Option<(Uuid, Uuid)> =
        sqlx::query_as("SELECT id, organization_id FROM mise_companies WHERE code='MISE-RET'")
            .fetch_optional(&mut *tx)
            .await?
    else {
        println!("Run seed-demo before seed-catalog.");
        return Ok(());
    };
    let (c_hosp, _): (Uuid, Uuid) =
        sqlx::query_as("SELECT id, organization_id FROM mise_companies WHERE code='MISE-HOSP'")
            .fetch_one(&mut *tx)
            .await?;
    let (c_srv, _): (Uuid, Uuid) =
        sqlx::query_as("SELECT id, organization_id FROM mise_companies WHERE code='MISE-SRV'")
            .fetch_one(&mut *tx)
            .await?;
    let (c_casp, o_casp): (Uuid, Uuid) =
        sqlx::query_as("SELECT id, organization_id FROM mise_companies WHERE code='CASP-AUTO'")
            .fetch_one(&mut *tx)
            .await?;

    let owner_id: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM mise_users WHERE email='owner@mise.az'")
            .fetch_optional(&mut *tx)
            .await?;
    let other_id: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM mise_users WHERE email='other@caspian.az'")
            .fetch_optional(&mut *tx)
            .await?;

    let b_ret_main: Uuid =
        sqlx::query_scalar("SELECT id FROM mise_branches WHERE company_id=$1 AND code='RET-MAIN'")
            .bind(c_ret)
            .fetch_one(&mut *tx)
            .await?;
    let b_ret_tire: Uuid =
        sqlx::query_scalar("SELECT id FROM mise_branches WHERE company_id=$1 AND code='RET-TIRE'")
            .bind(c_ret)
            .fetch_one(&mut *tx)
            .await?;
    let b_cafe: Uuid =
        sqlx::query_scalar("SELECT id FROM mise_branches WHERE company_id=$1 AND code='HOSP-CAFE'")
            .bind(c_hosp)
            .fetch_one(&mut *tx)
            .await?;
    let b_srv: Uuid =
        sqlx::query_scalar("SELECT id FROM mise_branches WHERE company_id=$1 AND code='SRV-MAIN'")
            .bind(c_srv)
            .fetch_one(&mut *tx)
            .await?;
    let b_casp: Uuid =
        sqlx::query_scalar("SELECT id FROM mise_branches WHERE company_id=$1 AND code='CASP-01'")
            .bind(c_casp)
            .fetch_one(&mut *tx)
            .await?;

    // Idempotent price lists (parity with Django seed_mise_catalog: retail-azn, wholesale-azn)
    let pl_now = Utc::now();
    sqlx::query(
        "INSERT INTO mise_price_lists
         (id, created_at, updated_at, organization_id, company_id, branch_id, code, name, currency, is_default, is_active)
         VALUES ($1,$2,$2,$3,$4,NULL,'retail-azn','Розничный AZN','AZN',true,true)
         ON CONFLICT (company_id, code) DO NOTHING",
    )
    .bind(Uuid::new_v4())
    .bind(pl_now)
    .bind(o_mise)
    .bind(c_ret)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO mise_price_lists
         (id, created_at, updated_at, organization_id, company_id, branch_id, code, name, currency, is_default, is_active)
         VALUES ($1,$2,$2,$3,$4,$5,'wholesale-azn','Оптовый AZN (от 5 шт)','AZN',false,true)
         ON CONFLICT (company_id, code) DO NOTHING",
    )
    .bind(Uuid::new_v4())
    .bind(pl_now)
    .bind(o_mise)
    .bind(c_ret)
    .bind(b_ret_main)
    .execute(&mut *tx)
    .await?;

    let wh_ret_1 = get_or_create_wh(
        &mut tx,
        o_mise,
        c_ret,
        b_ret_main,
        "WH-RET-1",
        "Основной склад магазина",
        true,
    )
    .await?;
    let wh_ret_2 = get_or_create_wh(
        &mut tx,
        o_mise,
        c_ret,
        b_ret_main,
        "WH-RET-2",
        "Резервный склад Баку",
        false,
    )
    .await?;
    let wh_tire = get_or_create_wh(
        &mut tx,
        o_mise,
        c_ret,
        b_ret_tire,
        "WH-TIRE-1",
        "Склад шин",
        true,
    )
    .await?;
    let wh_cafe = get_or_create_wh(
        &mut tx,
        o_mise,
        c_hosp,
        b_cafe,
        "WH-CAFE-1",
        "Склад кухни и бара",
        true,
    )
    .await?;
    let wh_srv = get_or_create_wh(
        &mut tx,
        o_mise,
        c_srv,
        b_srv,
        "WH-SRV-1",
        "Склад запчастей сервиса",
        true,
    )
    .await?;
    let wh_casp = get_or_create_wh(
        &mut tx,
        o_casp,
        c_casp,
        b_casp,
        "WH-CASP-1",
        "Склад автозапчастей",
        true,
    )
    .await?;
    for w in [wh_ret_1, wh_ret_2, wh_tire, wh_cafe, wh_srv, wh_casp] {
        ensure_warehouse_locations_tx(&mut tx, w).await?;
    }

    // UoM, brands, categories, attributes
    let u_pcs = ensure_uom(
        &mut tx,
        o_mise,
        c_ret,
        "pcs",
        "Штука",
        "Ədəd",
        "Piece",
        "шт",
        0,
    )
    .await?;
    let u_set = ensure_uom(
        &mut tx,
        o_mise,
        c_ret,
        "set",
        "Комплект",
        "Dəst",
        "Set",
        "компл",
        0,
    )
    .await?;
    let u_box = ensure_uom(
        &mut tx,
        o_mise,
        c_ret,
        "box",
        "Коробка",
        "Qutu",
        "Box",
        "кор",
        0,
    )
    .await?;
    let u_kg = ensure_uom(
        &mut tx,
        o_mise,
        c_ret,
        "kg",
        "Килограмм",
        "Kiloqram",
        "Kilogram",
        "кг",
        3,
    )
    .await?;
    let u_g = ensure_uom(&mut tx, o_mise, c_ret, "g", "Грамм", "Qram", "Gram", "г", 0).await?;
    let u_srv = ensure_uom(
        &mut tx,
        o_mise,
        c_ret,
        "srv",
        "Услуга",
        "Xidmət",
        "Service",
        "усл",
        0,
    )
    .await?;
    let _ = ensure_uom(&mut tx, o_mise, c_ret, "l", "Литр", "Litr", "Liter", "л", 3).await?;

    sqlx::query("INSERT INTO mise_uom_conversions (id, created_at, updated_at, organization_id, company_id, from_uom_id, to_uom_id, factor, is_active) VALUES ($1,$2,$2,$3,$4,$5,$6,12.000000,true) ON CONFLICT (company_id, from_uom_id, to_uom_id) DO NOTHING")
        .bind(Uuid::new_v4()).bind(Utc::now()).bind(o_mise).bind(c_ret).bind(u_box).bind(u_pcs).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO mise_uom_conversions (id, created_at, updated_at, organization_id, company_id, from_uom_id, to_uom_id, factor, is_active) VALUES ($1,$2,$2,$3,$4,$5,$6,1000.000000,true) ON CONFLICT (company_id, from_uom_id, to_uom_id) DO NOTHING")
        .bind(Uuid::new_v4()).bind(Utc::now()).bind(o_mise).bind(c_ret).bind(u_kg).bind(u_g).execute(&mut *tx).await?;

    let br_nord = ensure_brand(
        &mut tx,
        o_mise,
        c_ret,
        "nordline",
        "Nordline",
        "Повседневная одежда и обувь",
    )
    .await?;
    let br_kura = ensure_brand(
        &mut tx,
        o_mise,
        c_ret,
        "kura-tech",
        "KuraTech",
        "Аудио и мобильные аксессуары",
    )
    .await?;
    let br_absh = ensure_brand(
        &mut tx,
        o_mise,
        c_ret,
        "absheron-tire",
        "Absheron Tire",
        "Летние и зимние автошины",
    )
    .await?;
    let br_azfd = ensure_brand(
        &mut tx,
        o_mise,
        c_ret,
        "baku-fresh",
        "Baku Fresh",
        "Продукты и напитки",
    )
    .await?;
    let br_mise = ensure_brand(
        &mut tx,
        o_mise,
        c_ret,
        "mise-essentials",
        "Mise Essentials",
        "Собственная линейка",
    )
    .await?;

    let cat_apparel = ensure_cat(
        &mut tx,
        o_mise,
        c_ret,
        "apparel",
        "Одежда и обувь",
        "Geyim və ayaqqabı",
        "Apparel",
        "retail",
        None,
        10,
    )
    .await?;
    let cat_tshirts = ensure_cat(
        &mut tx,
        o_mise,
        c_ret,
        "tshirts",
        "Футболки и трикотаж",
        "Köynəklər",
        "T-Shirts",
        "retail",
        Some(cat_apparel),
        11,
    )
    .await?;
    let cat_outer = ensure_cat(
        &mut tx,
        o_mise,
        c_ret,
        "outerwear",
        "Верхняя одежда",
        "Üst geyim",
        "Outerwear",
        "retail",
        Some(cat_apparel),
        12,
    )
    .await?;
    let cat_shoes = ensure_cat(
        &mut tx,
        o_mise,
        c_ret,
        "footwear",
        "Обувь",
        "Ayaqqabı",
        "Footwear",
        "retail",
        Some(cat_apparel),
        13,
    )
    .await?;
    let cat_elec = ensure_cat(
        &mut tx,
        o_mise,
        c_ret,
        "electronics",
        "Электроника",
        "Elektronika",
        "Electronics",
        "retail",
        None,
        20,
    )
    .await?;
    let cat_audio = ensure_cat(
        &mut tx,
        o_mise,
        c_ret,
        "audio",
        "Аудио и наушники",
        "Audio və qulaqlıqlar",
        "Audio",
        "retail",
        Some(cat_elec),
        21,
    )
    .await?;
    let cat_acc = ensure_cat(
        &mut tx,
        o_mise,
        c_ret,
        "accessories",
        "Аксессуары",
        "Aksesuarlar",
        "Accessories",
        "retail",
        Some(cat_elec),
        22,
    )
    .await?;
    let cat_tires = ensure_cat(
        &mut tx,
        o_mise,
        c_ret,
        "tires",
        "Шины",
        "Təkərlər",
        "Tires",
        "hybrid",
        None,
        30,
    )
    .await?;
    let cat_tires_s = ensure_cat(
        &mut tx,
        o_mise,
        c_ret,
        "summer-tires",
        "Летние шины",
        "Yay təkərləri",
        "Summer Tires",
        "hybrid",
        Some(cat_tires),
        31,
    )
    .await?;
    let cat_tires_w = ensure_cat(
        &mut tx,
        o_mise,
        c_ret,
        "winter-tires",
        "Зимние шины",
        "Qış təkərləri",
        "Winter Tires",
        "hybrid",
        Some(cat_tires),
        32,
    )
    .await?;
    let cat_grc = ensure_cat(
        &mut tx,
        o_mise,
        c_ret,
        "grocery",
        "Продукты",
        "Ərzaq",
        "Grocery",
        "retail",
        None,
        40,
    )
    .await?;
    let cat_srv = ensure_cat(
        &mut tx,
        o_mise,
        c_ret,
        "tire-services",
        "Услуги и шиномонтаж",
        "Xidmətlər və montaj",
        "Services",
        "services",
        None,
        50,
    )
    .await?;

    let _ = ensure_attr(
        &mut tx,
        o_mise,
        c_ret,
        "size",
        "Размер",
        "Ölçü",
        "Size",
        "select",
        "",
        json!([{"value":"S"},{"value":"M"},{"value":"L"},{"value":"XL"}]),
        json!({}),
        true,
        false,
        10,
    )
    .await?;
    let _ = ensure_attr(
        &mut tx,
        o_mise,
        c_ret,
        "color",
        "Цвет",
        "Rəng",
        "Color",
        "text",
        "",
        json!([]),
        json!({}),
        true,
        false,
        20,
    )
    .await?;
    let _ = ensure_attr(
        &mut tx,
        o_mise,
        c_ret,
        "tire_width",
        "Ширина шины",
        "Təkər eni",
        "Tire Width",
        "number",
        "мм",
        json!([]),
        json!({"min":125,"max":355}),
        false,
        false,
        60,
    )
    .await?;
    let _ = ensure_attr(
        &mut tx,
        o_mise,
        c_ret,
        "tire_season",
        "Сезонность",
        "Mövsüm",
        "Seasonality",
        "select",
        "",
        json!([{"value":"summer"},{"value":"winter"},{"value":"all_season"}]),
        json!({}),
        false,
        false,
        90,
    )
    .await?;

    // 34 Retail Products
    let (p_tsh, _) = ensure_product(
        &mut tx,
        o_mise,
        c_ret,
        "APP-TSH-001",
        "Футболка базовая Nordline",
        "goods",
        Some(cat_tshirts),
        Some(br_nord),
        u_pcs,
        "14.00",
        "25.00",
        "20.00",
        "8",
        false,
        "4601000000011",
    )
    .await?;
    let v_ts_s = ensure_variant(
        &mut tx,
        o_mise,
        c_ret,
        p_tsh,
        "APP-TSH-001-S",
        "Футболка Nordline / S / Белый",
        None,
        None,
        "4601000000110",
    )
    .await?;
    let v_ts_m = ensure_variant(
        &mut tx,
        o_mise,
        c_ret,
        p_tsh,
        "APP-TSH-001-M",
        "Футболка Nordline / M / Чёрный",
        None,
        None,
        "4601000000127",
    )
    .await?;
    let v_ts_l = ensure_variant(
        &mut tx,
        o_mise,
        c_ret,
        p_tsh,
        "APP-TSH-001-L",
        "Футболка Nordline / L / Хаки",
        None,
        None,
        "4601000000134",
    )
    .await?;
    let mut app_pv = Vec::new();
    for (sku, name, buy, sell, minp, mins, cat, bc) in [
        (
            "APP-TSH-002",
            "Футболка Oversize Графит",
            "17.00",
            "32.00",
            "26.00",
            "6",
            cat_tshirts,
            "4601000000028",
        ),
        (
            "APP-POL-003",
            "Поло пике Синее",
            "22.00",
            "42.00",
            "34.00",
            "5",
            cat_tshirts,
            "4601000000035",
        ),
        (
            "APP-HOD-004",
            "Худи флис Nordline",
            "34.00",
            "69.00",
            "55.00",
            "5",
            cat_outer,
            "4601000000042",
        ),
        (
            "APP-JCK-005",
            "Куртка ветровка Caspian",
            "48.00",
            "95.00",
            "78.00",
            "4",
            cat_outer,
            "4601000000059",
        ),
        (
            "APP-JNS-006",
            "Джинсы Straight Индиго",
            "38.00",
            "74.00",
            "60.00",
            "5",
            cat_apparel,
            "4601000000066",
        ),
        (
            "APP-SHR-007",
            "Рубашка оксфорд Белая",
            "29.00",
            "54.00",
            "44.00",
            "4",
            cat_apparel,
            "4601000000073",
        ),
        (
            "APP-SNK-008",
            "Кроссовки City Walk",
            "52.00",
            "99.00",
            "82.00",
            "6",
            cat_shoes,
            "4601000000080",
        ),
        (
            "APP-SNK-009",
            "Кеды Canvas Белые",
            "31.00",
            "62.00",
            "49.00",
            "6",
            cat_shoes,
            "4601000000097",
        ),
        (
            "APP-BEL-010",
            "Ремень кожаный Классик",
            "16.00",
            "35.00",
            "28.00",
            "8",
            cat_apparel,
            "4601000000103",
        ),
    ] {
        app_pv.push(
            ensure_product(
                &mut tx,
                o_mise,
                c_ret,
                sku,
                name,
                "goods",
                Some(cat),
                Some(br_nord),
                u_pcs,
                buy,
                sell,
                minp,
                mins,
                false,
                bc,
            )
            .await?,
        );
    }

    let (p_hp, _) = ensure_product(
        &mut tx,
        o_mise,
        c_ret,
        "ELC-HDP-001",
        "Наушники беспроводные Kura Air",
        "goods",
        Some(cat_audio),
        Some(br_kura),
        u_pcs,
        "100.00",
        "165.00",
        "140.00",
        "6",
        false,
        "4602000000018",
    )
    .await?;
    let v_hp_blk = ensure_variant(
        &mut tx,
        o_mise,
        c_ret,
        p_hp,
        "ELC-HDP-001-BLK",
        "Kura Air / Чёрный",
        None,
        None,
        "4602000000117",
    )
    .await?;
    let v_hp_slv = ensure_variant(
        &mut tx,
        o_mise,
        c_ret,
        p_hp,
        "ELC-HDP-001-SLV",
        "Kura Air / Серебристый",
        None,
        None,
        "4602000000124",
    )
    .await?;
    let (p_tab, _) = ensure_product(
        &mut tx,
        o_mise,
        c_ret,
        "ELC-TAB-002",
        "Планшет Kura Tab 11",
        "goods",
        Some(cat_elec),
        Some(br_kura),
        u_pcs,
        "290.00",
        "429.00",
        "380.00",
        "4",
        false,
        "4602000000025",
    )
    .await?;
    let v_tab_128 = ensure_variant(
        &mut tx,
        o_mise,
        c_ret,
        p_tab,
        "ELC-TAB-002-128",
        "Kura Tab 11 / 128GB",
        None,
        None,
        "4602000000216",
    )
    .await?;
    let v_tab_256 = ensure_variant(
        &mut tx,
        o_mise,
        c_ret,
        p_tab,
        "ELC-TAB-002-256",
        "Kura Tab 11 / 256GB",
        Some("340.00"),
        Some("499.00"),
        "4602000000223",
    )
    .await?;
    let mut elec_pv = Vec::new();
    for (sku, name, buy, sell, minp, mins, cat, bc) in [
        (
            "ELC-SPK-003",
            "Колонка портативная Pulse Mini",
            "45.00",
            "79.00",
            "65.00",
            "5",
            cat_audio,
            "4602000000032",
        ),
        (
            "ELC-CHG-004",
            "Адаптер питания GaN 65W",
            "21.00",
            "39.00",
            "32.00",
            "10",
            cat_acc,
            "4602000000049",
        ),
        (
            "ELC-CBL-005",
            "Кабель USB-C 2м (оплётка)",
            "5.50",
            "12.00",
            "9.00",
            "20",
            cat_acc,
            "4602000000056",
        ),
        (
            "ELC-PBK-006",
            "Пауэрбанк 20000 мАч PD",
            "32.00",
            "58.00",
            "48.00",
            "6",
            cat_acc,
            "4602000000063",
        ),
        (
            "ELC-MSE-007",
            "Мышь беспроводная Ergo S",
            "19.00",
            "36.00",
            "29.00",
            "8",
            cat_acc,
            "4602000000070",
        ),
        (
            "ELC-KBD-008",
            "Клавиатура механическая TKL",
            "62.00",
            "109.00",
            "90.00",
            "4",
            cat_acc,
            "4602000000087",
        ),
        (
            "ELC-HUB-009",
            "USB-C хаб 7-в-1 HDMI",
            "26.00",
            "49.00",
            "40.00",
            "6",
            cat_acc,
            "4602000000094",
        ),
        (
            "ELC-WTC-010",
            "Смарт-часы Fit Band 4",
            "41.00",
            "75.00",
            "62.00",
            "5",
            cat_elec,
            "4602000000100",
        ),
    ] {
        elec_pv.push(
            ensure_product(
                &mut tx,
                o_mise,
                c_ret,
                sku,
                name,
                "goods",
                Some(cat),
                Some(br_kura),
                u_pcs,
                buy,
                sell,
                minp,
                mins,
                false,
                bc,
            )
            .await?,
        );
    }

    let mut tire_pv = Vec::new();
    for (sku, name, buy, sell, minp, mins, cat, bc) in [
        (
            "TIR-20555R16-S",
            "Шина 205/55 R16 Absheron Touring",
            "92.00",
            "135.00",
            "120.00",
            "8",
            cat_tires_s,
            "4603000000015",
        ),
        (
            "TIR-22545R17-S",
            "Шина 225/45 R17 Sport Plus",
            "118.00",
            "169.00",
            "150.00",
            "6",
            cat_tires_s,
            "4603000000022",
        ),
        (
            "TIR-19565R15-W",
            "Шина 195/65 R15 Winter Grip",
            "79.00",
            "119.00",
            "105.00",
            "8",
            cat_tires_w,
            "4603000000039",
        ),
        (
            "TIR-21560R16-W",
            "Шина 215/60 R16 Ice Pro",
            "105.00",
            "155.00",
            "138.00",
            "6",
            cat_tires_w,
            "4603000000046",
        ),
        (
            "TIR-23555R18-A",
            "Шина 235/55 R18 SUV All-Season",
            "140.00",
            "205.00",
            "185.00",
            "4",
            cat_tires,
            "4603000000053",
        ),
        (
            "TIR-18565R14-S",
            "Шина 185/65 R14 Eco City",
            "64.00",
            "95.00",
            "84.00",
            "8",
            cat_tires_s,
            "4603000000060",
        ),
    ] {
        tire_pv.push(
            ensure_product(
                &mut tx,
                o_mise,
                c_ret,
                sku,
                name,
                "goods",
                Some(cat),
                Some(br_absh),
                u_pcs,
                buy,
                sell,
                minp,
                mins,
                false,
                bc,
            )
            .await?,
        );
    }

    let mut grc_pv = Vec::new();
    for (sku, name, buy, sell, minp, mins, bc) in [
        (
            "GRC-OIL-001",
            "Масло оливковое Cold Press 500мл",
            "10.50",
            "18.00",
            "15.00",
            "10",
            "4604000000012",
        ),
        (
            "GRC-TEA-002",
            "Чай азербайджанский чёрный 250г",
            "4.80",
            "9.50",
            "8.00",
            "12",
            "4604000000029",
        ),
        (
            "GRC-HNY-003",
            "Мёд горный натуральный 500г",
            "11.00",
            "22.00",
            "18.50",
            "8",
            "4604000000036",
        ),
        (
            "GRC-NTR-004",
            "Вода минеральная Badamlı 1л",
            "0.60",
            "1.40",
            "1.10",
            "24",
            "4604000000043",
        ),
    ] {
        grc_pv.push(
            ensure_product(
                &mut tx,
                o_mise,
                c_ret,
                sku,
                name,
                "goods",
                Some(cat_grc),
                Some(br_azfd),
                u_pcs,
                buy,
                sell,
                minp,
                mins,
                true,
                bc,
            )
            .await?,
        );
    }
    ensure_product(
        &mut tx,
        o_mise,
        c_ret,
        "SRV-MNT-001",
        "Шиномонтаж и балансировка (1 колесо)",
        "service",
        Some(cat_srv),
        Some(br_mise),
        u_srv,
        "0.00",
        "15.00",
        "12.00",
        "0",
        false,
        "",
    )
    .await?;
    ensure_product(
        &mut tx,
        o_mise,
        c_ret,
        "SRV-STR-002",
        "Сезонное хранение шин (комплект)",
        "service",
        Some(cat_srv),
        Some(br_mise),
        u_srv,
        "0.00",
        "40.00",
        "35.00",
        "0",
        false,
        "",
    )
    .await?;
    ensure_product(
        &mut tx,
        o_mise,
        c_ret,
        "BND-WIN-001",
        "Комплект: 4 шины R16 + монтаж",
        "bundle",
        Some(cat_tires),
        Some(br_absh),
        u_set,
        "368.00",
        "560.00",
        "510.00",
        "0",
        false,
        "",
    )
    .await?;

    // Suppliers
    let s_tex = ensure_supplier(
        &mut tx,
        o_mise,
        c_ret,
        "sup-textile",
        "Baku Textile Co.",
        "+994 12 400 11 01",
        "orders@bakutextile.az",
        "Фарид Алиев",
        21,
    )
    .await?;
    let s_tech = ensure_supplier(
        &mut tx,
        o_mise,
        c_ret,
        "sup-kura-dist",
        "Caspian Tech Distribution",
        "+994 12 400 22 02",
        "b2b@caspiantech.az",
        "Нигяр Исмаилова",
        30,
    )
    .await?;
    let s_tir = ensure_supplier(
        &mut tx,
        o_mise,
        c_ret,
        "sup-absh-tire",
        "Absheron Tire Import",
        "+994 12 400 33 03",
        "supply@absherontire.az",
        "Орхан Мамедов",
        14,
    )
    .await?;
    let s_food = ensure_supplier(
        &mut tx,
        o_mise,
        c_ret,
        "sup-fresh-az",
        "Baku Fresh Agro",
        "+994 12 400 44 04",
        "sales@bakufresh.az",
        "Айсель Керимова",
        7,
    )
    .await?;
    let _ = ensure_supplier(
        &mut tx,
        o_mise,
        c_ret,
        "sup-pack-plus",
        "PackPlus Logistics",
        "+994 12 400 55 05",
        "info@packplus.az",
        "Рустам Гасымов",
        15,
    )
    .await?;

    let base_dt = Utc::now() - Duration::days(20);
    post_demo_po_grn(
        &mut tx,
        o_mise,
        c_ret,
        b_ret_main,
        wh_ret_1,
        s_tech,
        owner_id,
        "PO-RET-001",
        "GRN-RET-001",
        base_dt,
        vec![
            (p_hp, v_hp_blk, "10", "10", "100.00", "LOT-HP-A", None),
            (p_hp, v_hp_slv, "8", "8", "105.00", "LOT-HPS-A", None),
            (p_tab, v_tab_128, "5", "5", "285.00", "LOT-TAB-A", None),
            (
                elec_pv[0].0,
                elec_pv[0].1,
                "12",
                "12",
                "44.00",
                "LOT-SPK-A",
                None,
            ),
            (
                elec_pv[1].0,
                elec_pv[1].1,
                "25",
                "25",
                "20.50",
                "LOT-CHG-A",
                None,
            ),
            (
                elec_pv[2].0,
                elec_pv[2].1,
                "40",
                "40",
                "5.20",
                "LOT-CBL-A",
                None,
            ),
            (
                elec_pv[3].0,
                elec_pv[3].1,
                "3",
                "3",
                "32.00",
                "LOT-PBK-LOW",
                None,
            ),
            (
                elec_pv[4].0,
                elec_pv[4].1,
                "15",
                "15",
                "18.50",
                "LOT-MSE-A",
                None,
            ),
            (
                elec_pv[5].0,
                elec_pv[5].1,
                "2",
                "2",
                "61.00",
                "LOT-KBD-LOW",
                None,
            ),
        ],
    )
    .await?;
    post_demo_po_grn(
        &mut tx,
        o_mise,
        c_ret,
        b_ret_main,
        wh_ret_1,
        s_tech,
        owner_id,
        "PO-RET-002",
        "GRN-RET-002",
        base_dt + Duration::days(5),
        vec![
            (p_hp, v_hp_blk, "10", "10", "120.00", "LOT-HP-B", None),
            (p_tab, v_tab_256, "6", "6", "345.00", "LOT-TAB256-B", None),
        ],
    )
    .await?;
    post_demo_po_grn(
        &mut tx,
        o_mise,
        c_ret,
        b_ret_main,
        wh_ret_1,
        s_tex,
        owner_id,
        "PO-RET-003",
        "GRN-RET-003",
        base_dt + Duration::days(3),
        vec![
            (p_tsh, v_ts_s, "14", "14", "13.50", "LOT-TSS-1", None),
            (p_tsh, v_ts_m, "18", "18", "14.00", "LOT-TSM-1", None),
            (p_tsh, v_ts_l, "4", "4", "14.50", "LOT-TSL-LOW", None),
            (
                app_pv[3].0,
                app_pv[3].1,
                "2",
                "2",
                "48.00",
                "LOT-JCK-LOW",
                None,
            ),
            (
                app_pv[7].0,
                app_pv[7].1,
                "4",
                "4",
                "31.00",
                "LOT-SNK9-LOW",
                None,
            ),
        ],
    )
    .await?;
    post_demo_po_grn(
        &mut tx,
        o_mise,
        c_ret,
        b_ret_tire,
        wh_tire,
        s_tir,
        owner_id,
        "PO-TIRE-001",
        "GRN-TIRE-001",
        base_dt + Duration::days(7),
        vec![
            (
                tire_pv[0].0,
                tire_pv[0].1,
                "20",
                "12",
                "92.00",
                "LOT-T205-1",
                None,
            ),
            (
                tire_pv[3].0,
                tire_pv[3].1,
                "10",
                "4",
                "105.00",
                "LOT-T215-LOW",
                None,
            ),
        ],
    )
    .await?;
    post_demo_po_grn(
        &mut tx,
        o_mise,
        c_ret,
        b_ret_main,
        wh_ret_1,
        s_food,
        owner_id,
        "PO-GRC-001",
        "GRN-GRC-001",
        base_dt + Duration::days(10),
        vec![
            (
                grc_pv[2].0,
                grc_pv[2].1,
                "5",
                "5",
                "11.00",
                "LOT-HNY-LOW",
                Some(Utc::now().date_naive() + Duration::days(240)),
            ),
            (
                grc_pv[3].0,
                grc_pv[3].1,
                "48",
                "48",
                "0.58",
                "LOT-WTR-EXP",
                Some(Utc::now().date_naive() + Duration::days(120)),
            ),
        ],
    )
    .await?;

    // Sample transfer parity with Django seed_mise_catalog (TRF-RET-001).
    let exists_trf: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM mise_stock_transfers WHERE company_id=$1 AND number=$2")
            .bind(c_ret)
            .bind("TRF-RET-001")
            .fetch_optional(&mut *tx)
            .await?;
    if exists_trf.is_none() {
        let src_loc_id = get_default_location_tx(&mut tx, wh_ret_1, "main").await?;
        let dst_loc_id = get_default_location_tx(&mut tx, wh_ret_2, "main").await?;
        let src_loc = load_location_ctx_tx(&mut tx, src_loc_id).await?;
        let dst_loc = load_location_ctx_tx(&mut tx, dst_loc_id).await?;
        let trf_id = Uuid::new_v4();
        let now = Utc::now();
        let trf_num = "TRF-RET-001";
        sqlx::query(
            "INSERT INTO mise_stock_transfers (id, created_at, updated_at, organization_id, company_id, number, source_warehouse_id, source_location_id, dest_warehouse_id, dest_location_id, transit_location_id, use_in_transit, status, idempotency_key, notes, dispatched_at, received_at, created_by_id, posted_by_id) VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,NULL,false,'posted','seed:TRF-RET-001','Пополнение резервного склада Баку',$2,$2,$10,$10)",
        )
        .bind(trf_id)
        .bind(now)
        .bind(o_mise)
        .bind(c_ret)
        .bind(trf_num)
        .bind(wh_ret_1)
        .bind(src_loc_id)
        .bind(wh_ret_2)
        .bind(dst_loc_id)
        .bind(owner_id)
        .execute(&mut *tx)
        .await?;

        for (pid, vid, sku, qty_s) in [
            (p_tsh, v_ts_m, "APP-TSH-001-M", "4"),
            (p_hp, v_hp_blk, "ELC-HDP-001-BLK", "3"),
        ] {
            let line_id = Uuid::new_v4();
            let qty_d = q4(qty_s.parse()?);
            let (_, uc, tc, slices) = issue_stock_fifo_tx(
                &mut tx,
                &src_loc,
                pid,
                vid,
                sku,
                qty_d,
                "transfer_out",
                "stock_transfer",
                &trf_id.to_string(),
                trf_num,
                &format!("trf:{trf_id}:{line_id}:out"),
                false,
                true,
                Some(now),
                &format!("Seed {trf_num} out"),
                owner_id,
            )
            .await?;
            for (idx, s) in slices.iter().enumerate() {
                receive_stock_tx(
                    &mut tx,
                    &dst_loc,
                    pid,
                    vid,
                    s.qty,
                    s.unit_cost,
                    "transfer_in",
                    &s.batch_number,
                    s.expiry_date,
                    Some(s.received_at),
                    s.supplier_id,
                    "stock_transfer",
                    &trf_id.to_string(),
                    trf_num,
                    &format!("trf:{trf_id}:{line_id}:in:{idx}"),
                    &format!("Seed {trf_num} in"),
                    owner_id,
                )
                .await?;
            }
            sqlx::query(
                "INSERT INTO mise_stock_transfer_lines (id, created_at, updated_at, transfer_id, product_id, variant_id, qty, unit_cost, total_cost) VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8)",
            )
            .bind(line_id)
            .bind(now)
            .bind(trf_id)
            .bind(pid)
            .bind(vid)
            .bind(qty_d)
            .bind(uc)
            .bind(tc)
            .execute(&mut *tx)
            .await?;
        }
    }

    // Hospitality, Service & Caspian Motors tenants
    let uh_pcs = ensure_uom(
        &mut tx,
        o_mise,
        c_hosp,
        "pcs",
        "Штука",
        "Ədəd",
        "Piece",
        "шт",
        0,
    )
    .await?;
    let ch_d = ensure_cat(
        &mut tx,
        o_mise,
        c_hosp,
        "dishes",
        "Блюда и напитки",
        "Yeməklər",
        "Dishes",
        "restaurant",
        None,
        20,
    )
    .await?;
    let _ = ensure_supplier(
        &mut tx,
        o_mise,
        c_hosp,
        "sup-roast-az",
        "Caspian Coffee Roasters",
        "+994 12 500 11 01",
        "hello@caspianroast.az",
        "Тимур Гаджиев",
        10,
    )
    .await?;
    ensure_product(
        &mut tx,
        o_mise,
        c_hosp,
        "CFE-ESP-001",
        "Эспрессо",
        "dish",
        Some(ch_d),
        None,
        uh_pcs,
        "0.80",
        "4.00",
        "3.50",
        "0",
        false,
        "",
    )
    .await?;
    ensure_product(
        &mut tx,
        o_mise,
        c_hosp,
        "CFE-LAT-002",
        "Латте классический",
        "dish",
        Some(ch_d),
        None,
        uh_pcs,
        "1.60",
        "6.50",
        "5.50",
        "0",
        false,
        "",
    )
    .await?;

    let us_srv = ensure_uom(
        &mut tx,
        o_mise,
        c_srv,
        "srv",
        "Услуга",
        "Xidmət",
        "Service",
        "усл",
        0,
    )
    .await?;
    let cs_s = ensure_cat(
        &mut tx,
        o_mise,
        c_srv,
        "diagnostics",
        "Диагностика",
        "Diaqnostika",
        "Diagnostics",
        "services",
        None,
        10,
    )
    .await?;
    let _ = ensure_supplier(
        &mut tx,
        o_mise,
        c_srv,
        "sup-parts-lab",
        "MobileParts Baku",
        "+994 12 600 11 01",
        "parts@mobileparts.az",
        "Кямран Велиев",
        14,
    )
    .await?;
    ensure_product(
        &mut tx,
        o_mise,
        c_srv,
        "SRV-DGN-001",
        "Диагностика смартфона",
        "service",
        Some(cs_s),
        None,
        us_srv,
        "0.00",
        "20.00",
        "15.00",
        "0",
        false,
        "",
    )
    .await?;

    let uc_pcs = ensure_uom(
        &mut tx,
        o_casp,
        c_casp,
        "pcs",
        "Штука",
        "Ədəd",
        "Piece",
        "шт",
        0,
    )
    .await?;
    let cc_a = ensure_cat(
        &mut tx,
        o_casp,
        c_casp,
        "auto-parts",
        "Автозапчасти",
        "Avto ehtiyat hissələri",
        "Auto Parts",
        "retail",
        None,
        10,
    )
    .await?;
    let s_casp = ensure_supplier(
        &mut tx,
        o_casp,
        c_casp,
        "sup-casp-oem",
        "Ganja OEM Auto Supply",
        "+994 22 250 11 01",
        "oem@caspianauto.az",
        "Самир Набиев",
        20,
    )
    .await?;
    let (p_oil, v_oil) = ensure_product(
        &mut tx,
        o_casp,
        c_casp,
        "CASP-OIL-001",
        "Фильтр масляный OEM-1142",
        "goods",
        Some(cc_a),
        None,
        uc_pcs,
        "9.00",
        "19.00",
        "16.00",
        "10",
        false,
        "",
    )
    .await?;
    let (p_brk, v_brk) = ensure_product(
        &mut tx,
        o_casp,
        c_casp,
        "CASP-BRK-002",
        "Колодки тормозные передние",
        "goods",
        Some(cc_a),
        None,
        uc_pcs,
        "34.00",
        "68.00",
        "58.00",
        "6",
        false,
        "",
    )
    .await?;
    post_demo_po_grn(
        &mut tx,
        o_casp,
        c_casp,
        b_casp,
        wh_casp,
        s_casp,
        other_id,
        "PO-CASP-001",
        "GRN-CASP-001",
        base_dt + Duration::days(9),
        vec![
            (p_oil, v_oil, "20", "20", "9.00", "LOT-COIL-1", None),
            (p_brk, v_brk, "8", "8", "34.00", "LOT-CBRK-1", None),
        ],
    )
    .await?;

    tx.commit().await?;
    let p_cnt: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mise_products")
        .fetch_one(pool)
        .await?;
    let b_cnt: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mise_stock_balances")
        .fetch_one(pool)
        .await?;
    let s_cnt: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mise_suppliers")
        .fetch_one(pool)
        .await?;
    println!(
        "Mise catalog seed complete (Rust): products={p_cnt}, balances={b_cnt}, suppliers={s_cnt}"
    );
    Ok(())
}

async fn seed_pos(pool: &PgPool) -> anyhow::Result<()> {
    let mut tx = pool.begin().await?;
    let (org_mise, c_ret): (Uuid, Uuid) = sqlx::query_as(
        "SELECT organization_id, id FROM mise_companies WHERE code='MISE-RET' LIMIT 1",
    )
    .fetch_one(&mut *tx)
    .await
    .context("Run `mise-admin seed-demo` before `mise-admin seed-pos`.")?;

    let b_ret_main: Uuid = sqlx::query_scalar(
        "SELECT id FROM mise_branches WHERE company_id=$1 AND code='RET-MAIN' LIMIT 1",
    )
    .bind(c_ret)
    .fetch_one(&mut *tx)
    .await?;
    let wh_ret_main: Uuid = sqlx::query_scalar(
        "SELECT id FROM mise_warehouses WHERE branch_id=$1 AND is_default=true LIMIT 1",
    )
    .bind(b_ret_main)
    .fetch_one(&mut *tx)
    .await?;

    // Hybrid branch dedicated to Sprint 04 +48 AZN control shift.
    let b_pos_hyb = get_or_create_branch(
        &mut tx,
        org_mise,
        c_ret,
        "POS-HYB",
        "Гибридная точка POS",
        "Баку, пр. Хатаи, 18",
    )
    .await?;
    let wh_pos = get_or_create_wh(
        &mut tx,
        org_mise,
        c_ret,
        b_pos_hyb,
        "WH-POS-1",
        "Склад POS-точки",
        true,
    )
    .await?;
    ensure_profile(&mut tx, org_mise, c_ret, b_pos_hyb, "tire_shop", "hybrid").await?;
    ensure_warehouse_locations_tx(&mut tx, wh_pos).await?;
    let pos_main_loc_id = get_default_location_tx(&mut tx, wh_pos, "main").await?;
    let pos_loc = load_location_ctx_tx(&mut tx, pos_main_loc_id).await?;

    // Ensure cashier has access to POS-HYB alongside RET-MAIN (still excluded from HOSP-CAFE/SRV-MAIN/CASP-01).
    let cashier_id: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM mise_users WHERE lower(email)='cashier@mise.az' LIMIT 1",
    )
    .fetch_optional(&mut *tx)
    .await?;
    let cashier_role_id: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM mise_roles WHERE code='cashier' LIMIT 1")
            .fetch_optional(&mut *tx)
            .await?;
    if let (Some(cid_u), Some(rid_u)) = (cashier_id, cashier_role_id) {
        if let Some(mid) = sqlx::query_scalar::<_, Uuid>(
            "SELECT id FROM mise_memberships WHERE user_id=$1 AND organization_id=$2 AND role_id=$3 LIMIT 1",
        )
        .bind(cid_u)
        .bind(org_mise)
        .bind(rid_u)
        .fetch_optional(&mut *tx)
        .await?
        {
            sqlx::query("INSERT INTO mise_memberships_branches (membership_id, branch_id) VALUES ($1,$2) ON CONFLICT DO NOTHING")
                .bind(mid)
                .bind(b_pos_hyb)
                .execute(&mut *tx)
                .await?;
        }
    }

    // Registers: hybrid POS-HYB, retail RET-MAIN, and services SRV-MAIN.
    let now = Utc::now();
    #[allow(clippy::too_many_arguments)]
    async fn ensure_register(
        tx_ref: &mut Transaction<'_, Postgres>,
        now: chrono::DateTime<Utc>,
        org_id: Uuid,
        comp_id: Uuid,
        br_id: Uuid,
        wh_id: Uuid,
        code: &str,
        name: &str,
    ) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO mise_pos_registers
             (id, created_at, updated_at, organization_id, company_id, branch_id, warehouse_id, code, name, is_active)
             VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,true)
             ON CONFLICT (branch_id, code) DO NOTHING",
        )
        .bind(Uuid::new_v4())
        .bind(now)
        .bind(org_id)
        .bind(comp_id)
        .bind(br_id)
        .bind(wh_id)
        .bind(code)
        .bind(name)
        .execute(&mut **tx_ref)
        .await?;
        Ok(())
    }
    ensure_register(
        &mut tx,
        now,
        org_mise,
        c_ret,
        b_pos_hyb,
        wh_pos,
        "REG-POS-1",
        "Касса 1 · Гибрид",
    )
    .await?;
    ensure_register(
        &mut tx,
        now,
        org_mise,
        c_ret,
        b_ret_main,
        wh_ret_main,
        "REG-RET-1",
        "Касса 1 · Розница",
    )
    .await?;

    if let Some((c_srv, b_srv, wh_srv)) = sqlx::query_as::<_, (Uuid, Uuid, Uuid)>(
        "SELECT b.company_id, b.id, w.id
         FROM mise_branches b JOIN mise_warehouses w ON w.branch_id = b.id AND w.is_default = true
         WHERE b.code = 'SRV-MAIN' LIMIT 1",
    )
    .fetch_optional(&mut *tx)
    .await?
    {
        ensure_register(
            &mut tx,
            now,
            org_mise,
            c_srv,
            b_srv,
            wh_srv,
            "REG-SRV-1",
            "Касса 1 · Услуги",
        )
        .await?;
        let srv_uom = ensure_uom(
            &mut tx,
            org_mise,
            c_srv,
            "svc",
            "Услуга",
            "Xidmət",
            "Service",
            "усл",
            0,
        )
        .await?;
        let _ = ensure_product(
            &mut tx,
            org_mise,
            c_srv,
            "SRV-DIAG-01",
            "Диагностика авто",
            "service",
            None,
            None,
            srv_uom,
            "0.00",
            "30.00",
            "25.00",
            "0",
            false,
            "4760004000093",
        )
        .await?;
    }

    // Seed UoMs & exact +48 AZN control shift products for MISE-RET / WH-POS-1.
    let uom_pcs = ensure_uom(
        &mut tx,
        org_mise,
        c_ret,
        "pcs",
        "Штука",
        "Ədəd",
        "Piece",
        "шт",
        0,
    )
    .await?;
    let uom_svc = ensure_uom(
        &mut tx,
        org_mise,
        c_ret,
        "svc",
        "Услуга",
        "Xidmət",
        "Service",
        "усл",
        0,
    )
    .await?;

    let (tsh_pid, tsh_m_vid) = ensure_product(
        &mut tx,
        org_mise,
        c_ret,
        "POS-TSH-001",
        "Футболка Mise Classic",
        "goods",
        None,
        None,
        uom_pcs,
        "14.00",
        "25.00",
        "20.00",
        "2",
        false,
        "",
    )
    .await?;
    // Ensure explicit M and L variants (set default M SKU separately if needed).
    let tsh_m_vid = if sqlx::query_scalar::<_, Option<Uuid>>(
        "SELECT id FROM mise_product_variants WHERE company_id=$1 AND sku='POS-TSH-M' LIMIT 1",
    )
    .bind(c_ret)
    .fetch_optional(&mut *tx)
    .await?
    .flatten()
    .is_some()
    {
        sqlx::query_scalar(
            "SELECT id FROM mise_product_variants WHERE company_id=$1 AND sku='POS-TSH-M' LIMIT 1",
        )
        .bind(c_ret)
        .fetch_one(&mut *tx)
        .await?
    } else {
        sqlx::query("UPDATE mise_product_variants SET sku='POS-TSH-M', name='Футболка Mise Classic · M' WHERE id=$1")
            .bind(tsh_m_vid)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO mise_barcodes (id, created_at, updated_at, organization_id, company_id, product_id, variant_id, code, barcode_type, is_primary, is_active) VALUES ($1,$2,$2,$3,$4,$5,$6,'4760004000017','ean13',true,true) ON CONFLICT (company_id, code) DO NOTHING")
            .bind(Uuid::new_v4()).bind(now).bind(org_mise).bind(c_ret).bind(tsh_pid).bind(tsh_m_vid)
            .execute(&mut *tx).await?;
        tsh_m_vid
    };
    let tsh_l_vid = ensure_variant(
        &mut tx,
        org_mise,
        c_ret,
        tsh_pid,
        "POS-TSH-L",
        "Футболка Mise Classic · L",
        Some("14.00"),
        Some("25.00"),
        "4760004000024",
    )
    .await?;

    let (coffee_pid, coffee_vid) = ensure_product(
        &mut tx,
        org_mise,
        c_ret,
        "POS-COFFEE-01",
        "Кофе Mise 250 мл",
        "goods",
        None,
        None,
        uom_pcs,
        "1.50",
        "4.00",
        "3.00",
        "2",
        false,
        "4760004000031",
    )
    .await?;
    let (_mnt_pid, _mnt_vid) = ensure_product(
        &mut tx,
        org_mise,
        c_ret,
        "POS-MNT-01",
        "Монтаж колеса",
        "service",
        None,
        None,
        uom_svc,
        "0.00",
        "40.00",
        "30.00",
        "0",
        false,
        "4760004000048",
    )
    .await?;
    let (tire_pid, tire_vid) = ensure_product(
        &mut tx,
        org_mise,
        c_ret,
        "POS-TIRE-01",
        "Шина 205/55 R16 Summer",
        "goods",
        None,
        None,
        uom_pcs,
        "90.00",
        "135.00",
        "115.00",
        "2",
        false,
        "4760004000055",
    )
    .await?;

    // Receive exact opening balances into WH-POS-1 via idempotent FIFO receipt.
    let recv_items: &[(Uuid, Uuid, &str, &str, &str, &str)] = &[
        (
            tsh_pid,
            tsh_m_vid,
            "10",
            "14.00",
            "POS-OPEN-TSH-M",
            "seed-pos:wh-pos-1:tsh-m",
        ),
        (
            tsh_pid,
            tsh_l_vid,
            "8",
            "14.00",
            "POS-OPEN-TSH-L",
            "seed-pos:wh-pos-1:tsh-l",
        ),
        (
            coffee_pid,
            coffee_vid,
            "10",
            "1.50",
            "POS-OPEN-COFFEE",
            "seed-pos:wh-pos-1:coffee",
        ),
        (
            tire_pid,
            tire_vid,
            "6",
            "90.00",
            "POS-OPEN-TIRE",
            "seed-pos:wh-pos-1:tire",
        ),
    ];
    for (pid, vid, qty_s, cost_s, batch, idem) in recv_items {
        receive_stock_tx(
            &mut tx,
            &pos_loc,
            *pid,
            *vid,
            qty_s.parse::<Decimal>()?,
            cost_s.parse::<Decimal>()?,
            "opening",
            batch,
            None,
            None,
            None,
            "seed_pos",
            "",
            "SEED-POS",
            idem,
            "Sprint 04 control shift opening balance",
            None,
        )
        .await?;
    }

    tx.commit().await?;
    let reg_cnt: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mise_pos_registers")
        .fetch_one(pool)
        .await?;
    println!("POS seed complete: registers={reg_cnt}, branch=POS-HYB, WH-POS-1 (M=10, L=8, Coffee=10, Tire=6, Mounting=service).");
    Ok(())
}

async fn set_pin_if_missing(
    tx: &mut Transaction<'_, Postgres>,
    user_id: Uuid,
    pin: &str,
) -> anyhow::Result<()> {
    let existing: Option<Option<String>> =
        sqlx::query_scalar("SELECT pin_hash FROM mise_users WHERE id=$1")
            .bind(user_id)
            .fetch_optional(&mut **tx)
            .await?;
    if let Some(None) = existing {
        let h = hash_pin_pbkdf2(pin)?;
        sqlx::query("UPDATE mise_users SET pin_hash=$1, updated_at=now() WHERE id=$2")
            .bind(&h)
            .bind(user_id)
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}

async fn ensure_dining_zone(
    tx: &mut Transaction<'_, Postgres>,
    org_id: Uuid,
    comp_id: Uuid,
    branch_id: Uuid,
    code: &str,
    name: &str,
    sort: i32,
) -> anyhow::Result<Uuid> {
    if let Some(id) = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM mise_dining_zones WHERE branch_id=$1 AND code=$2",
    )
    .bind(branch_id)
    .bind(code)
    .fetch_optional(&mut **tx)
    .await?
    {
        return Ok(id);
    }
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO mise_dining_zones (id, organization_id, company_id, branch_id, code, name, sort_order)
         VALUES ($1,$2,$3,$4,$5,$6,$7)",
    )
    .bind(id)
    .bind(org_id)
    .bind(comp_id)
    .bind(branch_id)
    .bind(code)
    .bind(name)
    .bind(sort)
    .execute(&mut **tx)
    .await?;
    Ok(id)
}

#[allow(clippy::too_many_arguments)]
async fn ensure_mod_group_row(
    tx: &mut Transaction<'_, Postgres>,
    org_id: Uuid,
    comp_id: Uuid,
    code: &str,
    ru: &str,
    az: &str,
    en: &str,
    mode: &str,
    min_s: i32,
    max_s: i32,
    sort: i32,
) -> anyhow::Result<Uuid> {
    if let Some(id) = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM mise_modifier_groups WHERE company_id=$1 AND code=$2",
    )
    .bind(comp_id)
    .bind(code)
    .fetch_optional(&mut **tx)
    .await?
    {
        return Ok(id);
    }
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO mise_modifier_groups (id, organization_id, company_id, code, name_i18n, selection_mode, min_select, max_select, sort_order)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)",
    )
    .bind(id)
    .bind(org_id)
    .bind(comp_id)
    .bind(code)
    .bind(json!({"ru": ru, "az": az, "en": en}))
    .bind(mode)
    .bind(min_s)
    .bind(max_s)
    .bind(sort)
    .execute(&mut **tx)
    .await?;
    Ok(id)
}

async fn ensure_recipe_row(
    tx: &mut Transaction<'_, Postgres>,
    org_id: Uuid,
    comp_id: Uuid,
    pid: Uuid,
    station: &str,
    lines: &[(Uuid, &str, Option<&str>)],
) -> anyhow::Result<()> {
    let exists: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM mise_recipes WHERE product_id=$1 AND is_active=true",
    )
    .bind(pid)
    .fetch_one(&mut **tx)
    .await?;
    if exists > 0 {
        return Ok(());
    }
    let rid = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO mise_recipes (id, organization_id, company_id, product_id, version, is_active, output_qty, prep_station, prep_time_sec, notes)
         VALUES ($1,$2,$3,$4,1,true,1,$5,180,'Seed Döner BOM')",
    )
    .bind(rid)
    .bind(org_id)
    .bind(comp_id)
    .bind(pid)
    .bind(station)
    .execute(&mut **tx)
    .await?;
    for (iv, qty_s, on_type) in lines {
        sqlx::query(
            "INSERT INTO mise_recipe_lines (id, recipe_id, ingredient_variant_id, qty, applies_on_order_type)
             VALUES ($1,$2,$3,$4,$5)",
        )
        .bind(Uuid::new_v4())
        .bind(rid)
        .bind(iv)
        .bind(qty_s.parse::<Decimal>()?)
        .bind(on_type)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

async fn seed_doner(pool: &PgPool) -> anyhow::Result<()> {
    let mut tx = pool.begin().await?;
    let org_mise: Uuid =
        sqlx::query_scalar("SELECT id FROM mise_organizations WHERE slug='mise-holding' LIMIT 1")
            .fetch_optional(&mut *tx)
            .await?
            .context("Run `mise-admin seed-demo` before `mise-admin seed-doner`.")?;
    let c_hosp: Uuid = sqlx::query_scalar(
        "SELECT id FROM mise_companies WHERE organization_id=$1 AND code='MISE-HOSP' LIMIT 1",
    )
    .bind(org_mise)
    .fetch_optional(&mut *tx)
    .await?
    .context("MISE-HOSP company missing; run `mise-admin seed-demo` first.")?;

    let b_doner = get_or_create_branch(
        &mut tx,
        org_mise,
        c_hosp,
        "DONER-MAIN",
        "Mise Dönər · Низами",
        "Баку, ул. Низами, 42",
    )
    .await?;
    let wh_doner = get_or_create_wh(
        &mut tx,
        org_mise,
        c_hosp,
        b_doner,
        "WH-DONER-1",
        "Кухня / Склад Dönər",
        true,
    )
    .await?;
    ensure_profile(
        &mut tx,
        org_mise,
        c_hosp,
        b_doner,
        "doner_fast_casual",
        "restaurant",
    )
    .await?;
    ensure_warehouse_locations_tx(&mut tx, wh_doner).await?;
    let main_loc_id = get_default_location_tx(&mut tx, wh_doner, "main").await?;
    let loc = load_location_ctx_tx(&mut tx, main_loc_id).await?;

    // Register
    let reg_id: Uuid = if let Some(id) = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM mise_pos_registers WHERE branch_id=$1 AND code='REG-DONER-1'",
    )
    .bind(b_doner)
    .fetch_optional(&mut *tx)
    .await?
    {
        id
    } else {
        let id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO mise_pos_registers
             (id, created_at, updated_at, organization_id, company_id, branch_id, warehouse_id, code, name, is_active)
             VALUES ($1,now(),now(),$2,$3,$4,$5,'REG-DONER-1','Стойка Dönər · Касса 1',true)",
        )
        .bind(id)
        .bind(org_mise)
        .bind(c_hosp)
        .bind(b_doner)
        .bind(wh_doner)
        .execute(&mut *tx)
        .await?;
        id
    };

    // Ensure Sprint 05 permissions exist & assigned to roles
    let perm_map: Vec<(Uuid, String)> = sqlx::query_as("SELECT id, code FROM mise_permissions")
        .fetch_all(&mut *tx)
        .await?;
    let roles_rows: Vec<(Uuid, String)> = sqlx::query_as("SELECT id, code FROM mise_roles")
        .fetch_all(&mut *tx)
        .await?;
    for (rid, rcode) in &roles_rows {
        let codes: &[&str] = match rcode.as_str() {
            "owner" | "administrator" | "manager" => &[
                "pos.void_after_prep",
                "kitchen.view",
                "kitchen.manage",
                "recipes.manage",
                "intelligence.view",
            ],
            "kitchen_staff" => &["kitchen.view", "kitchen.manage"],
            "accountant" => &["intelligence.view"],
            _ => &[],
        };
        for c in codes {
            if let Some((pid, _)) = perm_map.iter().find(|(_, pc)| pc == c) {
                sqlx::query(
                    "INSERT INTO mise_roles_permissions (role_id, permission_id) VALUES ($1,$2) ON CONFLICT DO NOTHING",
                )
                .bind(rid)
                .bind(pid)
                .execute(&mut *tx)
                .await?;
            }
        }
    }

    // Staff accounts with PINs (waiter 1111, kitchen 2222, cashier 3333, manager 9999)
    let staff_pw = env::var("MISE_DEMO_STAFF_PASSWORD")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "MiseDoner2026!".into());
    let waiter_id = upsert_user(
        &mut tx,
        "waiter@mise.az",
        "Рашад Мамедов (Официант)",
        &staff_pw,
        "az",
    )
    .await?;
    let kitchen_id = upsert_user(
        &mut tx,
        "kitchen@mise.az",
        "Кямран Алиев (Донерщик)",
        &staff_pw,
        "az",
    )
    .await?;
    set_pin_if_missing(&mut tx, waiter_id, "1111").await?;
    set_pin_if_missing(&mut tx, kitchen_id, "2222").await?;

    let role_id_of = |code: &str| -> anyhow::Result<Uuid> {
        roles_rows
            .iter()
            .find(|(_, c)| c == code)
            .map(|(id, _)| *id)
            .with_context(|| format!("Missing role {code}"))
    };
    upsert_membership(
        &mut tx,
        waiter_id,
        org_mise,
        role_id_of("waiter")?,
        false,
        false,
        &[c_hosp],
        &[b_doner],
    )
    .await?;
    upsert_membership(
        &mut tx,
        kitchen_id,
        org_mise,
        role_id_of("kitchen_staff")?,
        false,
        false,
        &[c_hosp],
        &[b_doner],
    )
    .await?;

    if let Some(cashier_id) = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM mise_users WHERE lower(email)='cashier@mise.az' LIMIT 1",
    )
    .fetch_optional(&mut *tx)
    .await?
    {
        set_pin_if_missing(&mut tx, cashier_id, "3333").await?;
        let mid: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM mise_memberships WHERE user_id=$1 AND organization_id=$2 AND role_id=$3 LIMIT 1",
        )
        .bind(cashier_id)
        .bind(org_mise)
        .bind(role_id_of("cashier")?)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(m) = mid {
            sqlx::query("INSERT INTO mise_memberships_companies (membership_id, company_id) VALUES ($1,$2) ON CONFLICT DO NOTHING")
                .bind(m).bind(c_hosp).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO mise_memberships_branches (membership_id, branch_id) VALUES ($1,$2) ON CONFLICT DO NOTHING")
                .bind(m).bind(b_doner).execute(&mut *tx).await?;
        }
    }
    if let Some(mgr_id) = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM mise_users WHERE lower(email)='manager@mise.az' LIMIT 1",
    )
    .fetch_optional(&mut *tx)
    .await?
    {
        set_pin_if_missing(&mut tx, mgr_id, "9999").await?;
        let mid: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM mise_memberships WHERE user_id=$1 AND organization_id=$2 AND role_id=$3 LIMIT 1",
        )
        .bind(mgr_id)
        .bind(org_mise)
        .bind(role_id_of("manager")?)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(m) = mid {
            sqlx::query("INSERT INTO mise_memberships_companies (membership_id, company_id) VALUES ($1,$2) ON CONFLICT DO NOTHING")
                .bind(m).bind(c_hosp).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO mise_memberships_branches (membership_id, branch_id) VALUES ($1,$2) ON CONFLICT DO NOTHING")
                .bind(m).bind(b_doner).execute(&mut *tx).await?;
        }
    }

    // Dining zones & 12 tables
    let z_hall = ensure_dining_zone(&mut tx, org_mise, c_hosp, b_doner, "HALL", "Зал", 1).await?;
    let z_terrace =
        ensure_dining_zone(&mut tx, org_mise, c_hosp, b_doner, "TERRACE", "Терраса", 2).await?;

    for i in 1..=8 {
        let code = format!("T{i}");
        let name = format!("Стол {i}");
        let shape = if i % 4 == 0 { "rect" } else { "square" };
        let seats = if i % 4 == 0 { 6 } else { 4 };
        sqlx::query(
            "INSERT INTO mise_dining_tables (id, organization_id, company_id, branch_id, zone_id, code, name, seats_count, pos_x, pos_y, shape, sort_order)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)
             ON CONFLICT (branch_id, code) DO NOTHING",
        )
        .bind(Uuid::new_v4()).bind(org_mise).bind(c_hosp).bind(b_doner).bind(z_hall)
        .bind(&code).bind(&name).bind(seats).bind((i - 1) % 4).bind((i - 1) / 4).bind(shape).bind(i)
        .execute(&mut *tx).await?;
    }
    for i in 9..=12 {
        let code = format!("T{i}");
        let name = format!("Терраса {}", i - 8);
        sqlx::query(
            "INSERT INTO mise_dining_tables (id, organization_id, company_id, branch_id, zone_id, code, name, seats_count, pos_x, pos_y, shape, sort_order)
             VALUES ($1,$2,$3,$4,$5,$6,$7,4,$8,0,'round',$9)
             ON CONFLICT (branch_id, code) DO NOTHING",
        )
        .bind(Uuid::new_v4()).bind(org_mise).bind(c_hosp).bind(b_doner).bind(z_terrace)
        .bind(&code).bind(&name).bind(i - 9).bind(i)
        .execute(&mut *tx).await?;
    }

    // UOMs, Categories, Supplier
    let uom_pcs = ensure_uom(
        &mut tx,
        org_mise,
        c_hosp,
        "pcs",
        "Штука",
        "Ədəd",
        "Piece",
        "шт",
        0,
    )
    .await?;
    let uom_kg = ensure_uom(
        &mut tx,
        org_mise,
        c_hosp,
        "kg",
        "Килограмм",
        "Kiloqram",
        "Kilogram",
        "кг",
        4,
    )
    .await?;
    let cat_doner = ensure_cat(
        &mut tx,
        org_mise,
        c_hosp,
        "doner",
        "Донеры",
        "Dönərlər",
        "Döner",
        "restaurant",
        None,
        1,
    )
    .await?;
    let cat_sides = ensure_cat(
        &mut tx,
        org_mise,
        c_hosp,
        "sides",
        "Закуски и супы",
        "Qəlyanaltı və şorbalar",
        "Sides & Soups",
        "restaurant",
        None,
        2,
    )
    .await?;
    let cat_drinks = ensure_cat(
        &mut tx,
        org_mise,
        c_hosp,
        "drinks",
        "Напитки",
        "İçkilər",
        "Drinks",
        "restaurant",
        None,
        3,
    )
    .await?;
    let cat_ing = ensure_cat(
        &mut tx,
        org_mise,
        c_hosp,
        "ingredients",
        "Ингредиенты",
        "İnqrediyentlər",
        "Ingredients",
        "restaurant",
        None,
        9,
    )
    .await?;

    let _sup_id = ensure_supplier(
        &mut tx,
        org_mise,
        c_hosp,
        "SUP-DONER-1",
        "Bakı Ət Təchizat",
        "+994 50 555 10 20",
        "orders@bakiet.az",
        "Баку, Дарнагюль",
        14,
    )
    .await?;

    // Raw Ingredients & Semi-Finished Cooked Meat
    let (_, v_raw_chick) = ensure_product(
        &mut tx,
        org_mise,
        c_hosp,
        "ING-CHICK-RAW",
        "Куриное филе (сырое)",
        "ingredient",
        Some(cat_ing),
        None,
        uom_kg,
        "7.20",
        "0.00",
        "0.00",
        "15.00",
        false,
        "",
    )
    .await?;
    let (_, v_raw_beef) = ensure_product(
        &mut tx,
        org_mise,
        c_hosp,
        "ING-BEEF-RAW",
        "Говядина (сырая)",
        "ingredient",
        Some(cat_ing),
        None,
        uom_kg,
        "14.40",
        "0.00",
        "0.00",
        "10.00",
        false,
        "",
    )
    .await?;
    let (_, v_cook_chick) = ensure_product(
        &mut tx,
        org_mise,
        c_hosp,
        "SEMI-CHICK-SKW",
        "Курица на вертеле (готовая)",
        "semi_finished",
        Some(cat_ing),
        None,
        uom_kg,
        "10.00",
        "0.00",
        "0.00",
        "3.00",
        false,
        "",
    )
    .await?;
    let (_, v_cook_beef) = ensure_product(
        &mut tx,
        org_mise,
        c_hosp,
        "SEMI-BEEF-SKW",
        "Говядина на вертеле (готовая)",
        "semi_finished",
        Some(cat_ing),
        None,
        uom_kg,
        "20.00",
        "0.00",
        "0.00",
        "2.00",
        false,
        "",
    )
    .await?;
    let (_, v_lavash) = ensure_product(
        &mut tx,
        org_mise,
        c_hosp,
        "ING-LAVASH",
        "Лаваш тонкий",
        "ingredient",
        Some(cat_ing),
        None,
        uom_pcs,
        "0.25",
        "0.00",
        "0.00",
        "40.00",
        false,
        "",
    )
    .await?;
    let (_, v_sauce) = ensure_product(
        &mut tx,
        org_mise,
        c_hosp,
        "ING-SAUCE",
        "Фирменный соус",
        "ingredient",
        Some(cat_ing),
        None,
        uom_kg,
        "3.00",
        "0.00",
        "0.00",
        "2.00",
        false,
        "",
    )
    .await?;
    let (_, v_bag) = ensure_product(
        &mut tx,
        org_mise,
        c_hosp,
        "ING-BAG",
        "Упаковка с собой (пакет/фольга)",
        "ingredient",
        Some(cat_ing),
        None,
        uom_pcs,
        "0.15",
        "0.00",
        "0.00",
        "50.00",
        false,
        "",
    )
    .await?;

    // Dishes & Drinks
    let (p_d_chick, _) = ensure_product(
        &mut tx,
        org_mise,
        c_hosp,
        "DONER-CHICK",
        "Toyuq dönər",
        "dish",
        Some(cat_doner),
        None,
        uom_pcs,
        "1.60",
        "4.50",
        "3.50",
        "0.00",
        false,
        "",
    )
    .await?;
    let (p_d_beef, _) = ensure_product(
        &mut tx,
        org_mise,
        c_hosp,
        "DONER-BEEF",
        "Ət dönər",
        "dish",
        Some(cat_doner),
        None,
        uom_pcs,
        "2.50",
        "6.00",
        "4.50",
        "0.00",
        false,
        "",
    )
    .await?;
    let (p_fries, _) = ensure_product(
        &mut tx,
        org_mise,
        c_hosp,
        "SIDE-FRIES",
        "Kartof fri",
        "dish",
        Some(cat_sides),
        None,
        uom_pcs,
        "0.60",
        "2.50",
        "2.00",
        "0.00",
        false,
        "",
    )
    .await?;
    let (p_merci, _) = ensure_product(
        &mut tx,
        org_mise,
        c_hosp,
        "SOUP-MERCI",
        "Mərci şorbası",
        "dish",
        Some(cat_sides),
        None,
        uom_pcs,
        "0.80",
        "3.00",
        "2.50",
        "0.00",
        false,
        "",
    )
    .await?;
    let (_, v_ayran) = ensure_product(
        &mut tx,
        org_mise,
        c_hosp,
        "DRK-AYRAN",
        "Ayran 250 ml",
        "goods",
        Some(cat_drinks),
        None,
        uom_pcs,
        "0.40",
        "1.00",
        "0.80",
        "12.00",
        false,
        "4760011000011",
    )
    .await?;
    let (_, v_cola) = ensure_product(
        &mut tx,
        org_mise,
        c_hosp,
        "DRK-COLA",
        "Cola 330 ml",
        "goods",
        Some(cat_drinks),
        None,
        uom_pcs,
        "0.75",
        "1.50",
        "1.20",
        "12.00",
        false,
        "5449000000996",
    )
    .await?;
    let (_, v_water) = ensure_product(
        &mut tx,
        org_mise,
        c_hosp,
        "DRK-WATER",
        "Su 0.5L",
        "goods",
        Some(cat_drinks),
        None,
        uom_pcs,
        "0.25",
        "0.80",
        "0.60",
        "12.00",
        false,
        "4760011000028",
    )
    .await?;

    // Dishes should NOT track direct finished-goods inventory; recipes deduct ingredients!
    for pid in [p_d_chick, p_d_beef, p_fries, p_merci] {
        sqlx::query(
            "UPDATE mise_products SET track_inventory=false, track_batches=false WHERE id=$1",
        )
        .bind(pid)
        .execute(&mut *tx)
        .await?;
    }

    // Opening FIFO balances (idempotent by idempotency_key)
    let openings: &[(Uuid, &str, &str, &str, &str)] = &[
        (
            v_raw_chick,
            "50.0000",
            "7.2000",
            "SEED-DONER-CHICK",
            "seed-doner:open:raw-chick",
        ),
        (
            v_raw_beef,
            "20.0000",
            "14.4000",
            "SEED-DONER-BEEF",
            "seed-doner:open:raw-beef",
        ),
        (
            v_cook_beef,
            "6.0000",
            "20.0000",
            "SEED-DONER-CBEEF",
            "seed-doner:open:cook-beef",
        ),
        (
            v_lavash,
            "200.0000",
            "0.2500",
            "SEED-DONER-LAVASH",
            "seed-doner:open:lavash",
        ),
        (
            v_sauce,
            "10.0000",
            "3.0000",
            "SEED-DONER-SAUCE",
            "seed-doner:open:sauce",
        ),
        (
            v_bag,
            "200.0000",
            "0.1500",
            "SEED-DONER-BAG",
            "seed-doner:open:bag",
        ),
        (
            v_ayran,
            "60.0000",
            "0.4000",
            "SEED-DONER-AYRAN",
            "seed-doner:open:ayran",
        ),
        (
            v_cola,
            "48.0000",
            "0.7500",
            "SEED-DONER-COLA",
            "seed-doner:open:cola",
        ),
        (
            v_water,
            "48.0000",
            "0.2500",
            "SEED-DONER-WATER",
            "seed-doner:open:water",
        ),
    ];
    for (vid, qty_s, cost_s, bnum, idem) in openings {
        let pid: Uuid =
            sqlx::query_scalar("SELECT product_id FROM mise_product_variants WHERE id=$1")
                .bind(vid)
                .fetch_one(&mut *tx)
                .await?;
        receive_stock_tx(
            &mut tx,
            &loc,
            pid,
            *vid,
            qty_s.parse()?,
            cost_s.parse()?,
            "opening",
            bnum,
            None,
            None,
            None,
            "seed_doner",
            "",
            "SEED-DONER",
            idem,
            "Sprint 05 Döner opening stock",
            None,
        )
        .await?;
    }

    // Mount active 25 kg chicken skewer (72% yield => 18 kg @ 10.00 AZN/kg) if none exists yet
    let skw_exists: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM mise_skewer_batches WHERE branch_id=$1 AND number='SKW-SEED-001'",
    )
    .bind(b_doner)
    .fetch_one(&mut *tx)
    .await?;
    if skw_exists == 0 {
        let skw_id = Uuid::new_v4();
        let raw_pid: Uuid =
            sqlx::query_scalar("SELECT product_id FROM mise_product_variants WHERE id=$1")
                .bind(v_raw_chick)
                .fetch_one(&mut *tx)
                .await?;
        let cook_pid: Uuid =
            sqlx::query_scalar("SELECT product_id FROM mise_product_variants WHERE id=$1")
                .bind(v_cook_chick)
                .fetch_one(&mut *tx)
                .await?;
        let raw_kg: Decimal = "25.0000".parse()?;
        let yield_pct: Decimal = "72.00".parse()?;
        let cook_kg: Decimal = "18.0000".parse()?;
        let (_, _, raw_cost, _) = issue_stock_fifo_tx(
            &mut tx,
            &loc,
            raw_pid,
            v_raw_chick,
            "ING-CHICK-RAW",
            raw_kg,
            "production_out",
            "skewer_batch",
            &skw_id.to_string(),
            "SKW-SEED-001",
            "seed-doner:skewer:raw",
            false,
            false,
            Some(Utc::now()),
            "Mount seed chicken skewer",
            None,
        )
        .await?;
        let eff_uc = q4(raw_cost / cook_kg);
        let (_, out_batch_id, _, _) = receive_stock_tx(
            &mut tx,
            &loc,
            cook_pid,
            v_cook_chick,
            cook_kg,
            eff_uc,
            "production_in",
            "SKW-SEED-001",
            None,
            None,
            None,
            "skewer_batch",
            &skw_id.to_string(),
            "SKW-SEED-001",
            "seed-doner:skewer:cooked",
            "Cooked chicken skewer 72% yield",
            None,
        )
        .await?;
        sqlx::query(
            "INSERT INTO mise_skewer_batches
             (id, organization_id, company_id, branch_id, warehouse_id, number, status,
              raw_variant_id, cooked_variant_id, raw_weight_kg, expected_yield_pct, expected_cooked_kg,
              raw_cost_total, effective_unit_cost, output_batch_id, mounted_by_id, notes)
             VALUES ($1,$2,$3,$4,$5,'SKW-SEED-001','active',$6,$7,$8,$9,$10,$11,$12,$13,$14,'Утренний вертел 25 кг (выход 72%)')",
        )
        .bind(skw_id).bind(org_mise).bind(c_hosp).bind(b_doner).bind(wh_doner)
        .bind(v_raw_chick).bind(v_cook_chick).bind(raw_kg).bind(yield_pct).bind(cook_kg)
        .bind(raw_cost).bind(eff_uc).bind(out_batch_id).bind(kitchen_id)
        .execute(&mut *tx)
        .await?;
    }

    // Modifier groups: FORMAT, SIZE, CUSTOMIZE, EXTRAS
    let g_fmt = ensure_mod_group_row(
        &mut tx,
        org_mise,
        c_hosp,
        "FORMAT",
        "Подача",
        "Veriliş",
        "Format",
        "single_required",
        1,
        1,
        1,
    )
    .await?;
    let g_size = ensure_mod_group_row(
        &mut tx,
        org_mise,
        c_hosp,
        "SIZE",
        "Размер",
        "Ölçü",
        "Size",
        "single_required",
        1,
        1,
        2,
    )
    .await?;
    let g_cust = ensure_mod_group_row(
        &mut tx,
        org_mise,
        c_hosp,
        "CUSTOMIZE",
        "Правки",
        "Düzəlişlər",
        "Preferences",
        "multi",
        0,
        5,
        3,
    )
    .await?;
    let g_ext = ensure_mod_group_row(
        &mut tx,
        org_mise,
        c_hosp,
        "EXTRAS",
        "Добавки",
        "Əlavələr",
        "Extras",
        "multi",
        0,
        5,
        4,
    )
    .await?;

    #[allow(clippy::type_complexity)]
    let mods_spec: &[(
        Uuid,
        &str,
        &str,
        &str,
        &str,
        &str,
        Option<Uuid>,
        &str,
        bool,
        i32,
    )] = &[
        (
            g_fmt,
            "LAVASH",
            "Лаваш",
            "Lavaş",
            "Lavash",
            "0.00",
            None,
            "0.0000",
            true,
            1,
        ),
        (
            g_fmt, "BREAD", "Хлеб", "Çörək", "Bread", "0.00", None, "0.0000", false, 2,
        ),
        (
            g_fmt,
            "TOMBIK",
            "Томбик",
            "Tombik",
            "Tombik",
            "0.50",
            None,
            "0.0000",
            false,
            3,
        ),
        (
            g_fmt,
            "PLATE",
            "Порция",
            "Porsiyon",
            "Plate",
            "2.00",
            Some(v_cook_chick),
            "0.0500",
            false,
            4,
        ),
        (
            g_size, "NORMAL", "Normal", "Normal", "Normal", "0.00", None, "0.0000", true, 1,
        ),
        (
            g_size,
            "LARGE",
            "Böyük / Double",
            "Böyük / Double",
            "Large / Double",
            "2.00",
            Some(v_cook_chick),
            "0.0500",
            false,
            2,
        ),
        (
            g_cust,
            "NO_ONION",
            "Без лука",
            "Soğansız",
            "No onion",
            "0.00",
            None,
            "0.0000",
            false,
            1,
        ),
        (
            g_cust,
            "SPICY",
            "Острый",
            "Acılı",
            "Spicy",
            "0.00",
            None,
            "0.0000",
            false,
            2,
        ),
        (
            g_cust,
            "NO_SAUCE",
            "Без соуса",
            "Soussuz",
            "No sauce",
            "0.00",
            Some(v_sauce),
            "-0.0250",
            false,
            3,
        ),
        (
            g_ext,
            "EXTRA_CHEESE",
            "+ Сыр",
            "+ Pendir",
            "+ Cheese",
            "1.00",
            None,
            "0.0000",
            false,
            1,
        ),
        (
            g_ext,
            "EXTRA_MEAT",
            "+ Мясо 50г",
            "+ Ət 50q",
            "+ Extra meat 50g",
            "2.00",
            Some(v_cook_chick),
            "0.0500",
            false,
            2,
        ),
    ];
    for (gid, code, ru, az, en, price_s, ing_v, ing_q, is_def, sort) in mods_spec {
        sqlx::query(
            "INSERT INTO mise_modifiers (id, group_id, code, name_i18n, price_delta, ingredient_variant_id, ingredient_qty_delta, is_default, sort_order)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)
             ON CONFLICT (group_id, code) DO NOTHING",
        )
        .bind(Uuid::new_v4()).bind(gid).bind(code)
        .bind(json!({"ru": ru, "az": az, "en": en}))
        .bind(price_s.parse::<Decimal>()?).bind(ing_v).bind(ing_q.parse::<Decimal>()?).bind(is_def).bind(sort)
        .execute(&mut *tx).await?;
    }

    // Link modifier groups to döners
    for pid in [p_d_chick, p_d_beef] {
        for (idx, gid) in [g_fmt, g_size, g_cust, g_ext].iter().enumerate() {
            sqlx::query(
                "INSERT INTO mise_product_modifier_groups (id, product_id, modifier_group_id, sort_order)
                 VALUES ($1,$2,$3,$4) ON CONFLICT (product_id, modifier_group_id) DO NOTHING",
            )
            .bind(Uuid::new_v4()).bind(pid).bind(gid).bind(idx as i32)
            .execute(&mut *tx).await?;
        }
    }

    // Versioned recipes (including takeaway packaging!)
    ensure_recipe_row(
        &mut tx,
        org_mise,
        c_hosp,
        p_d_chick,
        "doner",
        &[
            (v_cook_chick, "0.1000", None),
            (v_lavash, "1.0000", None),
            (v_sauce, "0.0250", None),
            (v_bag, "1.0000", Some("takeaway")),
        ],
    )
    .await?;
    ensure_recipe_row(
        &mut tx,
        org_mise,
        c_hosp,
        p_d_beef,
        "doner",
        &[
            (v_cook_beef, "0.1000", None),
            (v_lavash, "1.0000", None),
            (v_sauce, "0.0250", None),
            (v_bag, "1.0000", Some("takeaway")),
        ],
    )
    .await?;
    ensure_recipe_row(
        &mut tx,
        org_mise,
        c_hosp,
        p_fries,
        "hot",
        &[(v_bag, "1.0000", Some("takeaway"))],
    )
    .await?;
    ensure_recipe_row(
        &mut tx,
        org_mise,
        c_hosp,
        p_merci,
        "hot",
        &[(v_bag, "1.0000", Some("takeaway"))],
    )
    .await?;

    tx.commit().await?;
    println!("Döner seed complete: branch=DONER-MAIN, register={reg_id}, tables=12, skewer=SKW-SEED-001 (25kg @ 72% = 18kg @ 10.00 AZN/kg).");
    println!("Staff PINs: waiter@mise.az=1111, kitchen@mise.az=2222, cashier@mise.az=3333, manager@mise.az=9999");
    Ok(())
}

async fn verify(pool: &PgPool) -> anyhow::Result<()> {
    let tables = [
        "mise_users",
        "mise_organizations",
        "mise_companies",
        "mise_branches",
        "mise_warehouses",
        "mise_products",
        "mise_product_variants",
        "mise_stock_batches",
        "mise_stock_balances",
        "mise_stock_movements",
        "mise_suppliers",
        "mise_goods_receipts",
    ];
    for t in tables {
        let sql = format!("SELECT COUNT(*) FROM {t}");
        let cnt: i64 = sqlx::query_scalar(&sql).fetch_one(pool).await?;
        println!("count {t}: {cnt}");
    }

    let neg_bal: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mise_stock_balances WHERE on_hand_qty < 0 OR reserved_qty < 0 OR reserved_qty > on_hand_qty OR total_value < 0").fetch_one(pool).await?;
    if neg_bal > 0 {
        bail!("INVARIANT VIOLATION: {neg_bal} invalid balance rows");
    }

    let bad_batches: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mise_stock_batches WHERE remaining_qty < 0 OR remaining_qty > initial_qty OR unit_cost < 0").fetch_one(pool).await?;
    if bad_batches > 0 {
        bail!("INVARIANT VIOLATION: {bad_batches} invalid batch rows");
    }

    let drift_l2b: i64 = sqlx::query_scalar(
        "WITH ledger AS (
            SELECT location_id, variant_id,
                   SUM(CASE WHEN direction='in' THEN qty ELSE -qty END)::numeric(18,4) AS net_qty,
                   SUM(CASE WHEN direction='in' THEN total_cost ELSE -total_cost END)::numeric(18,4) AS net_val,
                   COUNT(*)::bigint AS mov_cnt
            FROM mise_stock_movements GROUP BY location_id, variant_id
         )
         SELECT COUNT(*) FROM ledger l
         LEFT JOIN mise_stock_balances b ON b.location_id = l.location_id AND b.variant_id = l.variant_id
         WHERE COALESCE(b.on_hand_qty, 0) <> l.net_qty
            OR (CASE WHEN l.net_qty > 0 AND l.net_val > 0 THEN l.net_val ELSE 0 END) <> COALESCE(b.total_value, 0)
            OR COALESCE(b.movement_version, -1) <> l.mov_cnt",
    )
    .fetch_one(pool)
    .await?;
    if drift_l2b > 0 {
        bail!("INVARIANT VIOLATION: {drift_l2b} ledger rows drift from StockBalance (qty, value, or movement_version)");
    }

    let drift_b2l: i64 = sqlx::query_scalar(
        "WITH ledger AS (
            SELECT location_id, variant_id,
                   SUM(CASE WHEN direction='in' THEN qty ELSE -qty END)::numeric(18,4) AS net_qty,
                   SUM(CASE WHEN direction='in' THEN total_cost ELSE -total_cost END)::numeric(18,4) AS net_val,
                   COUNT(*)::bigint AS mov_cnt
            FROM mise_stock_movements GROUP BY location_id, variant_id
         )
         SELECT COUNT(*) FROM mise_stock_balances b
         LEFT JOIN ledger l ON l.location_id = b.location_id AND l.variant_id = b.variant_id
         WHERE b.on_hand_qty <> COALESCE(l.net_qty, 0)
            OR b.total_value <> (CASE WHEN COALESCE(l.net_qty, 0) > 0 AND COALESCE(l.net_val, 0) > 0 THEN l.net_val ELSE 0 END)
            OR b.movement_version <> COALESCE(l.mov_cnt, 0)",
    )
    .fetch_one(pool)
    .await?;
    if drift_b2l > 0 {
        bail!("INVARIANT VIOLATION: {drift_b2l} StockBalance rows drift from StockMovement ledger (extra balance, wrong value, or wrong version)");
    }

    // Active reservations must match reserved_qty bidirectionally.
    let res_drift: i64 = sqlx::query_scalar(
        "WITH active_res AS (
            SELECT location_id, variant_id, SUM(qty)::numeric(18,4) AS res_qty
            FROM mise_stock_reservations WHERE status = 'active'
            GROUP BY location_id, variant_id
         )
         SELECT COUNT(*) FROM mise_stock_balances b
         FULL OUTER JOIN active_res r ON r.location_id = b.location_id AND r.variant_id = b.variant_id
         WHERE COALESCE(b.reserved_qty, 0) <> COALESCE(r.res_qty, 0)",
    )
    .fetch_one(pool)
    .await?;
    if res_drift > 0 {
        bail!("INVARIANT VIOLATION: {res_drift} reserved_qty mismatches against active StockReservations");
    }

    // FIFO batch remaining_qty and ROUND(remaining_qty * unit_cost, 4) layer value must match StockBalance.
    // Rounding policy: per-layer ROUND(qty * unit_cost, 4) half-away-from-zero (PostgreSQL numeric round).
    let batch_drift: i64 = sqlx::query_scalar(
        "WITH batch_agg AS (
            SELECT location_id, variant_id,
                   SUM(remaining_qty)::numeric(18,4) AS rem_qty,
                   SUM(ROUND(remaining_qty * unit_cost, 4))::numeric(18,4) AS rem_val
            FROM mise_stock_batches WHERE remaining_qty > 0
            GROUP BY location_id, variant_id
         )
         SELECT COUNT(*) FROM mise_stock_balances b
         FULL OUTER JOIN batch_agg ba ON ba.location_id = b.location_id AND ba.variant_id = b.variant_id
         WHERE COALESCE(b.on_hand_qty, 0) <> COALESCE(ba.rem_qty, 0)
            OR COALESCE(b.total_value, 0) <> COALESCE(ba.rem_val, 0)",
    )
    .fetch_one(pool)
    .await?;
    if batch_drift > 0 {
        bail!("INVARIANT VIOLATION: {batch_drift} FIFO batch totals (qty or 4dp layer value) drift from StockBalance");
    }

    let transit_exc = find_transit_exceptions(pool).await?;
    if !transit_exc.is_empty() {
        bail!(
            "INVARIANT VIOLATION: {} open in_transit transfer lines have missing or ambiguous batch linkage (run `mise-admin transit-exceptions`)",
            transit_exc.len()
        );
    }

    // Sprint 04 POS invariants (safe even when POS tables are empty).
    let has_pos: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM information_schema.tables WHERE table_schema='public' AND table_name='mise_pos_shifts')",
    )
    .fetch_one(pool)
    .await?;
    if has_pos {
        let dup_open_shifts: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM (
                SELECT register_id FROM mise_pos_shifts WHERE status='open'
                GROUP BY register_id HAVING COUNT(*) > 1
             ) d",
        )
        .fetch_one(pool)
        .await?;
        if dup_open_shifts > 0 {
            bail!("INVARIANT VIOLATION: {dup_open_shifts} registers have multiple open shifts");
        }

        let bad_completed_sales: i64 = sqlx::query_scalar(
            "WITH pay_in AS (
                SELECT sale_id,
                       COALESCE(SUM(CASE WHEN method='cash' THEN amount ELSE 0 END), 0)::numeric(18,4) AS p_cash,
                       COALESCE(SUM(CASE WHEN method='card' THEN amount ELSE 0 END), 0)::numeric(18,4) AS p_card
                FROM mise_pos_payments
                WHERE status='confirmed' AND direction='in' AND sale_id IS NOT NULL AND refund_id IS NULL
                GROUP BY sale_id
             )
             SELECT COUNT(*) FROM mise_pos_sales s
             LEFT JOIN pay_in p ON p.sale_id = s.id
             WHERE s.status='completed'
               AND (s.paid_cash + s.paid_card <> s.total_amount
                    OR s.paid_cash <> COALESCE(p.p_cash, 0)
                    OR s.paid_card <> COALESCE(p.p_card, 0))",
        )
        .fetch_one(pool)
        .await?;
        if bad_completed_sales > 0 {
            bail!("INVARIANT VIOLATION: {bad_completed_sales} completed POS sales have payment mismatches");
        }

        let cancelled_active_pays: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM mise_pos_payments p
             JOIN mise_pos_sales s ON s.id = p.sale_id
             WHERE s.status='cancelled' AND p.status='confirmed' AND p.direction='in'",
        )
        .fetch_one(pool)
        .await?;
        if cancelled_active_pays > 0 {
            bail!("INVARIANT VIOLATION: {cancelled_active_pays} cancelled POS sales still have confirmed incoming payments");
        }

        let bad_refund_allocs: i64 = sqlx::query_scalar(
            "WITH alloc_sum AS (
                SELECT rl.refund_id, COALESCE(SUM(ra.total_cost), 0)::numeric(18,4) AS restored
                FROM mise_pos_refund_lines rl
                LEFT JOIN mise_pos_refund_allocations ra ON ra.refund_line_id = rl.id
                GROUP BY rl.refund_id
             )
             SELECT COUNT(*) FROM mise_pos_refunds r
             LEFT JOIN alloc_sum a ON a.refund_id = r.id
             WHERE r.status='completed' AND r.total_cost_restored <> COALESCE(a.restored, 0)",
        )
        .fetch_one(pool)
        .await?;
        if bad_refund_allocs > 0 {
            bail!("INVARIANT VIOLATION: {bad_refund_allocs} completed POS refunds have restored-cost allocation drift");
        }
    }

    let has_rest: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_schema='public' AND table_name='mise_skewer_batches')",
    )
    .fetch_one(pool)
    .await?;
    if has_rest {
        let bad_skewers: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM mise_skewer_batches s
             LEFT JOIN mise_stock_batches b ON b.id = s.output_batch_id
             WHERE s.output_batch_id IS NULL OR b.id IS NULL OR b.initial_qty <> s.expected_cooked_kg",
        )
        .fetch_one(pool)
        .await?;
        if bad_skewers > 0 {
            bail!("INVARIANT VIOLATION: {bad_skewers} skewer batches have broken FIFO batch links");
        }

        let bad_settled: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM mise_restaurant_order_lines WHERE settled_qty < 0 OR settled_qty > qty",
        )
        .fetch_one(pool)
        .await?;
        if bad_settled > 0 {
            bail!(
                "INVARIANT VIOLATION: {bad_settled} restaurant order lines exceed settled bounds"
            );
        }
    }

    println!("VERIFY OK: bidirectional ledger/balance qty+value+version, reservations, FIFO batch layers (4dp policy), open in_transit links, POS, and restaurant invariants are clean.");
    Ok(())
}

async fn find_transit_exceptions(
    pool: &PgPool,
) -> anyhow::Result<Vec<(String, Uuid, String, Decimal, Decimal, String)>> {
    #[allow(clippy::type_complexity)]
    let rows: Vec<(Uuid, String, Option<Uuid>, Uuid, Uuid, String, Decimal)> = sqlx::query_as(
        "SELECT t.id, t.number, t.transit_location_id, l.id, l.variant_id, v.sku, l.qty
         FROM mise_stock_transfers t
         JOIN mise_stock_transfer_lines l ON l.transfer_id = t.id
         JOIN mise_product_variants v ON v.id = l.variant_id
         WHERE t.status = 'in_transit'
         ORDER BY t.number, l.id",
    )
    .fetch_all(pool)
    .await?;

    let mut exceptions = Vec::new();
    for (trf_id, number, transit_loc_id, line_id, var_id, sku, expected_qty) in rows {
        let Some(tl_id) = transit_loc_id else {
            exceptions.push((
                number,
                line_id,
                sku,
                expected_qty,
                ZERO,
                "missing_transit_location".into(),
            ));
            continue;
        };
        let trf_id_str = trf_id.to_string();
        let line_id_str = line_id.to_string();
        let exact_qty: Decimal = sqlx::query_scalar(
            "SELECT COALESCE(SUM(remaining_qty), 0)::numeric(18,4) FROM mise_stock_batches
             WHERE location_id=$1 AND variant_id=$2 AND remaining_qty > 0
               AND source_doc_type='stock_transfer' AND source_doc_id=$3 AND source_line_id=$4",
        )
        .bind(tl_id)
        .bind(var_id)
        .bind(&trf_id_str)
        .bind(&line_id_str)
        .fetch_one(pool)
        .await?;
        if exact_qty == expected_qty {
            continue;
        }
        if exact_qty > ZERO {
            exceptions.push((
                number,
                line_id,
                sku,
                expected_qty,
                exact_qty,
                "exact_line_qty_mismatch".into(),
            ));
            continue;
        }
        let same_var_lines: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM mise_stock_transfer_lines WHERE transfer_id=$1 AND variant_id=$2",
        )
        .bind(trf_id)
        .bind(var_id)
        .fetch_one(pool)
        .await?;
        let legacy_qty: Decimal = sqlx::query_scalar(
            "SELECT COALESCE(SUM(remaining_qty), 0)::numeric(18,4) FROM mise_stock_batches
             WHERE location_id=$1 AND variant_id=$2 AND remaining_qty > 0
               AND source_doc_type='stock_transfer' AND source_doc_id=$3 AND source_line_id=''",
        )
        .bind(tl_id)
        .bind(var_id)
        .bind(&trf_id_str)
        .fetch_one(pool)
        .await?;
        if same_var_lines == 1 && legacy_qty == expected_qty {
            continue;
        }
        let reason = if same_var_lines > 1 {
            "ambiguous_legacy_multi_line_same_variant"
        } else if legacy_qty > ZERO {
            "legacy_qty_mismatch"
        } else {
            "missing_transit_batches"
        };
        exceptions.push((
            number,
            line_id,
            sku,
            expected_qty,
            legacy_qty,
            reason.into(),
        ));
    }
    Ok(exceptions)
}

async fn transit_exceptions(pool: &PgPool) -> anyhow::Result<()> {
    let exc = find_transit_exceptions(pool).await?;
    if exc.is_empty() {
        println!(
            "TRANSIT_EXCEPTIONS OK: zero open ambiguous or missing in_transit transfer lines."
        );
        return Ok(());
    }
    for (num, line_id, sku, expected, matched, reason) in exc {
        println!(
            "{}",
            json!({
                "transfer": num,
                "line_id": line_id,
                "sku": sku,
                "expected_qty": format!("{expected:.4}"),
                "matched_qty": format!("{matched:.4}"),
                "reason": reason,
            })
        );
    }
    Ok(())
}

async fn bench_seed(pool: &PgPool, count: usize, company_code: &str) -> anyhow::Result<()> {
    let mut tx = pool.begin().await?;
    let (cid, oid): (Uuid, Uuid) =
        sqlx::query_as("SELECT id, organization_id FROM mise_companies WHERE code=$1")
            .bind(company_code)
            .fetch_one(&mut *tx)
            .await?;
    let uom_id: Uuid =
        sqlx::query_scalar("SELECT id FROM mise_uoms WHERE company_id=$1 ORDER BY code LIMIT 1")
            .bind(cid)
            .fetch_one(&mut *tx)
            .await?;
    let (wh_id, br_id): (Uuid, Uuid) = sqlx::query_as(
        "SELECT id, branch_id FROM mise_warehouses WHERE company_id=$1 AND is_default=true LIMIT 1",
    )
    .bind(cid)
    .fetch_one(&mut *tx)
    .await?;
    let loc_id = get_default_location_tx(&mut tx, wh_id, "main").await?;
    let now = Utc::now();

    let existing: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM mise_products WHERE company_id=$1 AND sku LIKE 'BENCH-%'",
    )
    .bind(cid)
    .fetch_one(&mut *tx)
    .await?;
    if existing as usize >= count {
        println!("bench-seed: already have {existing} synthetic BENCH-* products (>= {count}).");
        return Ok(());
    }

    let chunk = 1000usize;
    let start = existing as usize;
    for base in (start..count).step_by(chunk) {
        let end = (base + chunk).min(count);
        let n = end - base;
        let mut p_ids = Vec::with_capacity(n);
        let mut v_ids = Vec::with_capacity(n);
        let mut names = Vec::with_capacity(n);
        let mut skus = Vec::with_capacity(n);
        let mut prices = Vec::with_capacity(n);
        let mut costs = Vec::with_capacity(n);
        let mut qtys = Vec::with_capacity(n);
        let mut vals = Vec::with_capacity(n);
        let mut b_ids = Vec::with_capacity(n);
        let mut bc_ids = Vec::with_capacity(n);
        let mut bcs = Vec::with_capacity(n);
        let mut lot_ids = Vec::with_capacity(n);
        let mut lots = Vec::with_capacity(n);

        for i in base..end {
            p_ids.push(Uuid::new_v4());
            v_ids.push(Uuid::new_v4());
            b_ids.push(Uuid::new_v4());
            bc_ids.push(Uuid::new_v4());
            lot_ids.push(Uuid::new_v4());
            let grp = i % 97;
            names.push(format!("Bench Item {i:06} Şəhər {grp}"));
            skus.push(format!("BENCH-{i:06}"));
            bcs.push(format!("99{:011}", i));
            lots.push(format!("BENCH-LOT-{i:06}"));
            let c = Decimal::from(10 + (i % 90) as i64);
            let p = Decimal::from(20 + (i % 150) as i64);
            let q = Decimal::from((i % 25) as i64 + 1);
            costs.push(c);
            prices.push(p);
            qtys.push(q);
            vals.push(q * c);
        }

        sqlx::query(
            "INSERT INTO mise_products
             (id, created_at, updated_at, organization_id, company_id, name, name_i18n, sku, product_type, base_uom_id,
              purchase_price, retail_price, min_price, track_inventory, track_batches, track_expiry, min_stock_qty, description, extension_metadata, is_archived, is_active)
             SELECT u.id, $1, $1, $2, $3, u.name, jsonb_build_object('ru', u.name, 'az', u.name, 'en', u.name), u.sku, 'goods', $4,
                    u.cost, u.price, u.cost, true, true, false, 5.0000, '', '{}'::jsonb, false, true
             FROM UNNEST($5::uuid[], $6::text[], $7::text[], $8::numeric[], $9::numeric[]) AS u(id, name, sku, cost, price)",
        ).bind(now).bind(oid).bind(cid).bind(uom_id)
         .bind(&p_ids).bind(&names).bind(&skus).bind(&costs).bind(&prices)
         .execute(&mut *tx).await?;

        sqlx::query(
            "INSERT INTO mise_product_variants
             (id, created_at, updated_at, organization_id, company_id, product_id, name, sku, is_default, is_archived, is_active)
             SELECT u.vid, $1, $1, $2, $3, u.pid, u.name, u.sku, true, false, true
             FROM UNNEST($4::uuid[], $5::uuid[], $6::text[], $7::text[]) AS u(vid, pid, name, sku)",
        ).bind(now).bind(oid).bind(cid).bind(&v_ids).bind(&p_ids).bind(&names).bind(&skus)
         .execute(&mut *tx).await?;

        sqlx::query(
            "INSERT INTO mise_barcodes
             (id, created_at, updated_at, organization_id, company_id, product_id, variant_id, code, barcode_type, is_primary, is_active)
             SELECT u.bcid, $1, $1, $2, $3, u.pid, u.vid, u.code, 'ean13', true, true
             FROM UNNEST($4::uuid[], $5::uuid[], $6::uuid[], $7::text[]) AS u(bcid, pid, vid, code)",
        ).bind(now).bind(oid).bind(cid).bind(&bc_ids).bind(&p_ids).bind(&v_ids).bind(&bcs)
         .execute(&mut *tx).await?;

        sqlx::query(
            "INSERT INTO mise_stock_balances
             (id, created_at, updated_at, organization_id, company_id, branch_id, warehouse_id, location_id, product_id, variant_id,
              on_hand_qty, reserved_qty, total_value, avg_unit_cost)
             SELECT u.bid, $1, $1, $2, $3, $4, $5, $6, u.pid, u.vid, u.qty, 0, u.val, u.cost
             FROM UNNEST($7::uuid[], $8::uuid[], $9::uuid[], $10::numeric[], $11::numeric[], $12::numeric[]) AS u(bid, pid, vid, qty, val, cost)",
        ).bind(now).bind(oid).bind(cid).bind(br_id).bind(wh_id).bind(loc_id)
         .bind(&b_ids).bind(&p_ids).bind(&v_ids).bind(&qtys).bind(&vals).bind(&costs)
         .execute(&mut *tx).await?;

        sqlx::query(
            "INSERT INTO mise_stock_batches
             (id, created_at, updated_at, organization_id, company_id, branch_id, warehouse_id, location_id, product_id, variant_id,
              batch_number, received_at, expiry_date, unit_cost, initial_qty, remaining_qty, supplier_id,
              source_doc_type, source_doc_id, source_line_id, is_quarantined, is_damaged, idempotency_key)
             SELECT u.lid, $1, $1, $2, $3, $4, $5, $6, u.pid, u.vid, u.lot, $1, NULL, u.cost, u.qty, u.qty, NULL,
                    'bench_seed', '', '', false, false, ''
             FROM UNNEST($7::uuid[], $8::uuid[], $9::uuid[], $10::text[], $11::numeric[], $12::numeric[]) AS u(lid, pid, vid, lot, cost, qty)",
        ).bind(now).bind(oid).bind(cid).bind(br_id).bind(wh_id).bind(loc_id)
         .bind(&lot_ids).bind(&p_ids).bind(&v_ids).bind(&lots).bind(&costs).bind(&qtys)
         .execute(&mut *tx).await?;
    }
    tx.commit().await?;
    println!("bench-seed complete: total BENCH-* products for {company_code} = {count}");
    Ok(())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let cfg = AppConfig::from_env()?;
    let pool = create_pool(&cfg.database_url, 8).await?;

    match cli.cmd {
        Cmd::Migrate => {
            MIGRATOR.run(&pool).await?;
            println!("SQLx migrations applied successfully.");
        }
        Cmd::AdoptDjangoSchema => adopt_django_schema(&pool).await?,
        Cmd::SeedDemo => seed_demo(&pool).await?,
        Cmd::SeedCatalog => seed_catalog(&pool).await?,
        Cmd::SeedPos => seed_pos(&pool).await?,
        Cmd::SeedDoner => seed_doner(&pool).await?,
        Cmd::Verify => verify(&pool).await?,
        Cmd::TransitExceptions => transit_exceptions(&pool).await?,
        Cmd::RebuildStock => {
            let mut tx = pool.begin().await?;
            let n = rebuild_stock_balances_for_company(&mut tx, None).await?;
            tx.commit().await?;
            println!("Rebuilt {n} StockBalance rows from immutable StockMovement ledger.");
        }
        Cmd::BenchSeed {
            count,
            company_code,
        } => bench_seed(&pool, count, &company_code).await?,
    }
    Ok(())
}
