//! Sprint 04: Retail/Services/Hybrid POS module.
//!
//! Strictly excludes restaurant tables, modifiers, recipes, and KDS (reserved for Sprint 05).
//! Reuses the existing FIFO inventory ledger (`crate::inventory`) inside PostgreSQL transactions —
//! there is no second stock engine.
//!
//! Partial refund cost restoration policy:
//! Slices are restored strictly from the original sale line's `mise_stock_movement_allocations`
//! rows in deterministic FIFO consumption order `(batch.received_at, batch.created_at, batch.id, alloc.id)`,
//! skipping quantities already restored by prior completed refunds (`mise_pos_refund_allocations`).
//! Each restored slice writes a new `sale_return` batch/movement at the exact original `unit_cost`
//! so original batches remain immutable and `mise-admin verify` stays exact.
//!
//! Partial refund money rounding policy:
//! All monetary values are `rust_decimal::Decimal` stored in PostgreSQL `numeric(18,4)` and rounded
//! half-away-from-zero (`q2`) for AZN display/totals. On the final remaining units of a sale line,
//! `line_amount = line_total - refunded_amount` so partial refunds sum to the exact original line total.

use std::collections::{BTreeMap, HashMap};

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use chrono::{DateTime, Utc};
use mise_core::audit::{record_audit_event, record_audit_event_tx};
use mise_core::auth::AuthUser;
use mise_core::decimal::{fmt2, fmt4, parse_decimal_field, q2, q4, ZERO};
use mise_core::rbac::user_has_permission;
use mise_core::tenancy::{
    assert_branch_access, get_accessible_branch_ids, parse_uuid_param, BranchScope,
};
use mise_core::{AppError, AppResult};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{PgPool, Postgres, QueryBuilder, Transaction};
use uuid::Uuid;

use crate::catalog::paginated_response;
use crate::inventory::{
    gen_doc_number, get_default_location_tx, issue_stock_fifo_tx, load_location_ctx_tx,
    receive_stock_with_source_tx, LocationCtx,
};
use crate::state::AppState;

const COST_KEYS: &[&str] = &[
    "total_cost",
    "unit_cost",
    "line_cost",
    "total_cost_restored",
    "cost_restored",
    "cogs",
    "gross_profit",
    "gross_margin_percent",
];

pub(crate) fn strip_cost_keys(obj: &mut Value) {
    if let Value::Object(map) = obj {
        for k in COST_KEYS {
            map.remove(*k);
        }
    }
}

pub(crate) fn opt_str(body: &Value, key: &str) -> String {
    body.get(key)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string()
}

pub(crate) fn parse_money_ge0(body: &Value, key: &str, default_zero: bool) -> AppResult<Decimal> {
    let raw = match body.get(key) {
        Some(v) if !v.is_null() => v,
        _ if default_zero => return Ok(ZERO),
        _ => return Err(AppError::field_error(key, "This field is required.")),
    };
    let val = parse_decimal_field(raw, key).map_err(|m| AppError::field_error(key, &m))?;
    let rounded = q2(val);
    if rounded < ZERO {
        return Err(AppError::field_error(key, "Amount cannot be negative."));
    }
    Ok(rounded)
}

pub(crate) fn parse_qty_gt0(raw: &Value, key: &str) -> AppResult<Decimal> {
    let val = parse_decimal_field(raw, key).map_err(|m| AppError::field_error(key, &m))?;
    let rounded = q4(val);
    if rounded <= ZERO {
        return Err(AppError::field_error(
            key,
            "Quantity must be greater than zero.",
        ));
    }
    Ok(rounded)
}

pub(crate) async fn require_branch_perm(
    state: &AppState,
    user: &AuthUser,
    branch_id: Uuid,
    perm_code: &str,
) -> AppResult<BranchScope> {
    let scope = assert_branch_access(&state.pool, user, branch_id).await?;
    if !user_has_permission(
        &state.pool,
        user.id,
        perm_code,
        Some(scope.organization_id),
        Some(scope.id),
    )
    .await?
    {
        if let Err(e) = record_audit_event(
            &state.pool,
            "access.denied",
            "pos",
            &branch_id.to_string(),
            Some(user.id),
            &user.email,
            Some(scope.organization_id),
            Some(scope.company_id),
            Some(scope.id),
            json!({ "missing_permission": perm_code }),
        )
        .await
        {
            tracing::error!(error = %e, "failed to record pos access.denied audit event");
        }
        return Err(AppError::Forbidden(format!(
            "Permission '{perm_code}' is required."
        )));
    }
    Ok(scope)
}

pub(crate) async fn can_view_cost(
    state: &AppState,
    user_id: Uuid,
    scope: &BranchScope,
) -> AppResult<bool> {
    user_has_permission(
        &state.pool,
        user_id,
        "finance.view_cost",
        Some(scope.organization_id),
        Some(scope.id),
    )
    .await
}

pub(crate) async fn scoped_branch_ids(
    state: &AppState,
    user: &AuthUser,
    perm_code: &str,
    raw_branch: Option<&str>,
) -> AppResult<Vec<Uuid>> {
    if let Some(raw) = raw_branch.filter(|s| !s.is_empty()) {
        let bid = parse_uuid_param(raw, "branch_id")?;
        require_branch_perm(state, user, bid, perm_code).await?;
        return Ok(vec![bid]);
    }
    let accessible = get_accessible_branch_ids(&state.pool, user.id, None, None).await?;
    let mut allowed = Vec::new();
    for bid in accessible {
        let scope = assert_branch_access(&state.pool, user, bid).await?;
        if user_has_permission(
            &state.pool,
            user.id,
            perm_code,
            Some(scope.organization_id),
            Some(scope.id),
        )
        .await?
        {
            allowed.push(bid);
        }
    }
    Ok(allowed)
}

pub(crate) fn is_unique_violation(err: &sqlx::Error) -> bool {
    matches!(err, sqlx::Error::Database(db) if db.code().as_deref() == Some("23505"))
}

// ---------- Shared balance lock helper (same invariant as inventory.rs) ----------

async fn lock_or_create_balance_tx(
    tx: &mut Transaction<'_, Postgres>,
    loc: &LocationCtx,
    product_id: Uuid,
    variant_id: Uuid,
) -> AppResult<(Uuid, Decimal, Decimal)> {
    if let Some(r) = sqlx::query_as::<_, (Uuid, Decimal, Decimal)>(
        "SELECT id, on_hand_qty, reserved_qty FROM mise_stock_balances
         WHERE location_id=$1 AND variant_id=$2 FOR UPDATE",
    )
    .bind(loc.id)
    .bind(variant_id)
    .fetch_optional(&mut **tx)
    .await?
    {
        return Ok(r);
    }
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO mise_stock_balances
         (id, created_at, updated_at, organization_id, company_id, branch_id, warehouse_id, location_id, product_id, variant_id,
          on_hand_qty, reserved_qty, total_value, avg_unit_cost, movement_version)
         VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,0,0,0,0,0)
         ON CONFLICT (location_id, variant_id) DO NOTHING",
    )
    .bind(Uuid::new_v4())
    .bind(now)
    .bind(loc.organization_id)
    .bind(loc.company_id)
    .bind(loc.branch_id)
    .bind(loc.warehouse_id)
    .bind(loc.id)
    .bind(product_id)
    .bind(variant_id)
    .execute(&mut **tx)
    .await?;
    let r: (Uuid, Decimal, Decimal) = sqlx::query_as(
        "SELECT id, on_hand_qty, reserved_qty FROM mise_stock_balances
         WHERE location_id=$1 AND variant_id=$2 FOR UPDATE",
    )
    .bind(loc.id)
    .bind(variant_id)
    .fetch_one(&mut **tx)
    .await?;
    Ok(r)
}

// ---------- DTO fetchers ----------

async fn fetch_register_dto(pool: &PgPool, id: Uuid) -> AppResult<Value> {
    #[derive(sqlx::FromRow)]
    struct Row {
        id: Uuid,
        organization_id: Uuid,
        company_id: Uuid,
        company_name: String,
        currency: String,
        timezone: String,
        branch_id: Uuid,
        branch_name: String,
        branch_code: String,
        warehouse_id: Uuid,
        warehouse_name: String,
        business_mode: Option<String>,
        code: String,
        name: String,
        is_active: bool,
        active_shift_id: Option<Uuid>,
        active_shift_number: Option<String>,
        active_shift_opened_at: Option<DateTime<Utc>>,
        active_shift_cashier_name: Option<String>,
    }
    let r: Row = sqlx::query_as(
        "SELECT r.id, r.organization_id, r.company_id, c.name AS company_name, c.currency, c.timezone,
                r.branch_id, b.name AS branch_name, b.code AS branch_code,
                r.warehouse_id, w.name AS warehouse_name, bp.mode AS business_mode,
                r.code, r.name, r.is_active,
                s.id AS active_shift_id, s.number AS active_shift_number,
                s.opened_at AS active_shift_opened_at, u.full_name AS active_shift_cashier_name
         FROM mise_pos_registers r
         JOIN mise_companies c ON c.id = r.company_id
         JOIN mise_branches b ON b.id = r.branch_id
         JOIN mise_warehouses w ON w.id = r.warehouse_id
         LEFT JOIN mise_business_profiles bp ON bp.branch_id = r.branch_id
         LEFT JOIN mise_pos_shifts s ON s.register_id = r.id AND s.status = 'open'
         LEFT JOIN mise_users u ON u.id = s.opened_by_id
         WHERE r.id = $1",
    )
    .bind(id)
    .fetch_one(pool)
    .await?;
    Ok(json!({
        "id": r.id,
        "organization": r.organization_id,
        "company": r.company_id,
        "company_name": r.company_name,
        "currency": r.currency,
        "timezone": r.timezone,
        "branch": r.branch_id,
        "branch_name": r.branch_name,
        "branch_code": r.branch_code,
        "warehouse": r.warehouse_id,
        "warehouse_name": r.warehouse_name,
        "business_mode": r.business_mode.unwrap_or_else(|| "retail".into()),
        "code": r.code,
        "name": r.name,
        "is_active": r.is_active,
        "active_shift_id": r.active_shift_id,
        "active_shift_number": r.active_shift_number,
        "active_shift_opened_at": r.active_shift_opened_at.map(|d| d.to_rfc3339()),
        "active_shift_cashier_name": r.active_shift_cashier_name,
    }))
}

#[derive(Debug, Clone)]
struct ShiftTotals {
    cash_in: Decimal,
    cash_out: Decimal,
    card_in: Decimal,
    card_out: Decimal,
    expected_cash: Decimal,
    card_net: Decimal,
    sales_count: i64,
    gross_sales: Decimal,
    refunds_count: i64,
    refunds_total: Decimal,
    net_sales: Decimal,
    open_draft_sales_count: i64,
    unsettled_sales_count: i64,
    pending_refunds_count: i64,
}

async fn compute_shift_totals_tx(
    tx: &mut Transaction<'_, Postgres>,
    shift_id: Uuid,
    opening_float: Decimal,
) -> AppResult<ShiftTotals> {
    let (cash_in, cash_out, card_in, card_out): (Decimal, Decimal, Decimal, Decimal) = sqlx::query_as(
        "SELECT
            COALESCE(SUM(CASE WHEN method='cash' AND direction='in' THEN amount ELSE 0 END), 0)::numeric(18,4),
            COALESCE(SUM(CASE WHEN method='cash' AND direction='out' THEN amount ELSE 0 END), 0)::numeric(18,4),
            COALESCE(SUM(CASE WHEN method='card' AND direction='in' THEN amount ELSE 0 END), 0)::numeric(18,4),
            COALESCE(SUM(CASE WHEN method='card' AND direction='out' THEN amount ELSE 0 END), 0)::numeric(18,4)
         FROM mise_pos_payments
         WHERE shift_id = $1 AND status = 'confirmed'",
    )
    .bind(shift_id)
    .fetch_one(&mut **tx)
    .await?;

    let (sales_count, gross_sales): (i64, Decimal) = sqlx::query_as(
        "SELECT COUNT(*)::bigint, COALESCE(SUM(total_amount), 0)::numeric(18,4)
         FROM mise_pos_sales WHERE shift_id = $1 AND status = 'completed'",
    )
    .bind(shift_id)
    .fetch_one(&mut **tx)
    .await?;

    let (refunds_count, refunds_total): (i64, Decimal) = sqlx::query_as(
        "SELECT COUNT(*)::bigint, COALESCE(SUM(total_amount), 0)::numeric(18,4)
         FROM mise_pos_refunds WHERE shift_id = $1 AND status = 'completed'",
    )
    .bind(shift_id)
    .fetch_one(&mut **tx)
    .await?;

    let open_draft_sales_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM mise_pos_sales WHERE shift_id = $1 AND status = 'draft'",
    )
    .bind(shift_id)
    .fetch_one(&mut **tx)
    .await?;

    let unsettled_sales_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM mise_pos_sales WHERE shift_id = $1 AND status = 'partially_paid'",
    )
    .bind(shift_id)
    .fetch_one(&mut **tx)
    .await?;

    let pending_refunds_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM mise_pos_refunds WHERE shift_id = $1 AND status = 'pending_approval'",
    )
    .bind(shift_id)
    .fetch_one(&mut **tx)
    .await?;

    let expected_cash = q2(opening_float + cash_in - cash_out);
    let card_net = q2(card_in - card_out);
    let net_sales = q2(gross_sales - refunds_total);

    Ok(ShiftTotals {
        cash_in: q2(cash_in),
        cash_out: q2(cash_out),
        card_in: q2(card_in),
        card_out: q2(card_out),
        expected_cash,
        card_net,
        sales_count,
        gross_sales: q2(gross_sales),
        refunds_count,
        refunds_total: q2(refunds_total),
        net_sales,
        open_draft_sales_count,
        unsettled_sales_count,
        pending_refunds_count,
    })
}

async fn fetch_shift_dto(pool: &PgPool, id: Uuid) -> AppResult<Value> {
    #[derive(sqlx::FromRow)]
    struct Row {
        id: Uuid,
        organization_id: Uuid,
        company_id: Uuid,
        branch_id: Uuid,
        branch_name: String,
        warehouse_id: Uuid,
        register_id: Uuid,
        register_code: String,
        register_name: String,
        opened_by_id: Uuid,
        opened_by_name: String,
        closed_by_id: Option<Uuid>,
        closed_by_name: Option<String>,
        number: String,
        status: String,
        currency: String,
        opening_float: Decimal,
        expected_cash: Option<Decimal>,
        counted_cash: Option<Decimal>,
        cash_discrepancy: Option<Decimal>,
        discrepancy_note: String,
        opened_at: DateTime<Utc>,
        closed_at: Option<DateTime<Utc>>,
    }
    let r: Row = sqlx::query_as(
        "SELECT s.id, s.organization_id, s.company_id, s.branch_id, b.name AS branch_name,
                s.warehouse_id, s.register_id, reg.code AS register_code, reg.name AS register_name,
                s.opened_by_id, uo.full_name AS opened_by_name,
                s.closed_by_id, uc.full_name AS closed_by_name,
                s.number, s.status, s.currency, s.opening_float, s.expected_cash, s.counted_cash,
                s.cash_discrepancy, s.discrepancy_note, s.opened_at, s.closed_at
         FROM mise_pos_shifts s
         JOIN mise_branches b ON b.id = s.branch_id
         JOIN mise_pos_registers reg ON reg.id = s.register_id
         JOIN mise_users uo ON uo.id = s.opened_by_id
         LEFT JOIN mise_users uc ON uc.id = s.closed_by_id
         WHERE s.id = $1",
    )
    .bind(id)
    .fetch_one(pool)
    .await?;

    let mut tx = pool.begin().await?;
    let totals = compute_shift_totals_tx(&mut tx, id, r.opening_float).await?;
    tx.commit().await?;

    Ok(json!({
        "id": r.id,
        "organization": r.organization_id,
        "company": r.company_id,
        "branch": r.branch_id,
        "branch_name": r.branch_name,
        "warehouse": r.warehouse_id,
        "register": r.register_id,
        "register_code": r.register_code,
        "register_name": r.register_name,
        "opened_by": r.opened_by_id,
        "opened_by_name": r.opened_by_name,
        "closed_by": r.closed_by_id,
        "closed_by_name": r.closed_by_name,
        "number": r.number,
        "status": r.status,
        "currency": r.currency,
        "opening_float": fmt2(r.opening_float),
        "cash_in": fmt2(totals.cash_in),
        "cash_out": fmt2(totals.cash_out),
        "card_in": fmt2(totals.card_in),
        "card_out": fmt2(totals.card_out),
        "card_net": fmt2(totals.card_net),
        "expected_cash": fmt2(r.expected_cash.unwrap_or(totals.expected_cash)),
        "counted_cash": r.counted_cash.map(fmt2),
        "cash_discrepancy": r.cash_discrepancy.map(fmt2),
        "discrepancy_note": r.discrepancy_note,
        "sales_count": totals.sales_count,
        "gross_sales": fmt2(totals.gross_sales),
        "refunds_count": totals.refunds_count,
        "refunds_total": fmt2(totals.refunds_total),
        "net_sales": fmt2(totals.net_sales),
        "open_draft_sales_count": totals.open_draft_sales_count,
        "unsettled_sales_count": totals.unsettled_sales_count,
        "pending_refunds_count": totals.pending_refunds_count,
        "opened_at": r.opened_at.to_rfc3339(),
        "closed_at": r.closed_at.map(|d| d.to_rfc3339()),
    }))
}

async fn fetch_sale_dto(pool: &PgPool, id: Uuid, include_cost: bool) -> AppResult<Value> {
    #[derive(sqlx::FromRow)]
    struct SaleRow {
        id: Uuid,
        organization_id: Uuid,
        company_id: Uuid,
        branch_id: Uuid,
        branch_name: String,
        warehouse_id: Uuid,
        register_id: Uuid,
        register_code: String,
        register_name: String,
        shift_id: Uuid,
        shift_number: String,
        cashier_id: Uuid,
        cashier_name: String,
        number: String,
        status: String,
        currency: String,
        subtotal: Decimal,
        total_amount: Decimal,
        paid_cash: Decimal,
        paid_card: Decimal,
        cash_tendered: Decimal,
        cash_change: Decimal,
        total_cost: Decimal,
        is_simulated_payment: bool,
        idempotency_key: String,
        cancel_reason: String,
        notes: String,
        created_at: DateTime<Utc>,
        completed_at: Option<DateTime<Utc>>,
        cancelled_at: Option<DateTime<Utc>>,
    }
    let s: SaleRow = sqlx::query_as(
        "SELECT s.id, s.organization_id, s.company_id, s.branch_id, b.name AS branch_name,
                s.warehouse_id, s.register_id, reg.code AS register_code, reg.name AS register_name,
                s.shift_id, sh.number AS shift_number, s.cashier_id, u.full_name AS cashier_name,
                s.number, s.status, s.currency, s.subtotal, s.total_amount, s.paid_cash, s.paid_card,
                s.cash_tendered, s.cash_change, s.total_cost, s.is_simulated_payment,
                s.idempotency_key, s.cancel_reason, s.notes, s.created_at, s.completed_at, s.cancelled_at
         FROM mise_pos_sales s
         JOIN mise_branches b ON b.id = s.branch_id
         JOIN mise_pos_registers reg ON reg.id = s.register_id
         JOIN mise_pos_shifts sh ON sh.id = s.shift_id
         JOIN mise_users u ON u.id = s.cashier_id
         WHERE s.id = $1",
    )
    .bind(id)
    .fetch_one(pool)
    .await?;

    #[derive(sqlx::FromRow)]
    struct LineRow {
        id: Uuid,
        product_id: Uuid,
        variant_id: Uuid,
        product_name_snap: String,
        variant_name_snap: String,
        sku_snap: String,
        product_type_snap: String,
        track_inventory_snap: bool,
        uom_symbol_snap: String,
        qty: Decimal,
        unit_price: Decimal,
        line_total: Decimal,
        unit_cost: Decimal,
        line_cost: Decimal,
        refunded_qty: Decimal,
        refunded_amount: Decimal,
        stock_movement_id: Option<Uuid>,
        reservation_id: Option<Uuid>,
    }
    let lines_raw: Vec<LineRow> = sqlx::query_as(
        "SELECT id, product_id, variant_id, product_name_snap, variant_name_snap, sku_snap,
                product_type_snap, track_inventory_snap, uom_symbol_snap, qty, unit_price,
                line_total, unit_cost, line_cost, refunded_qty, refunded_amount,
                stock_movement_id, reservation_id
         FROM mise_pos_sale_lines WHERE sale_id = $1 ORDER BY created_at ASC, id ASC",
    )
    .bind(id)
    .fetch_all(pool)
    .await?;

    let mut lines = Vec::with_capacity(lines_raw.len());
    for l in lines_raw {
        let mut obj = json!({
            "id": l.id,
            "product": l.product_id,
            "variant": l.variant_id,
            "product_name": l.product_name_snap,
            "variant_name": l.variant_name_snap,
            "sku": l.sku_snap,
            "product_type": l.product_type_snap,
            "track_inventory": l.track_inventory_snap,
            "uom_symbol": l.uom_symbol_snap,
            "qty": fmt4(l.qty),
            "unit_price": fmt2(l.unit_price),
            "line_total": fmt2(l.line_total),
            "refunded_qty": fmt4(l.refunded_qty),
            "refunded_amount": fmt2(l.refunded_amount),
            "refundable_qty": fmt4(q4(l.qty - l.refunded_qty)),
            "stock_movement_id": l.stock_movement_id,
            "reservation_id": l.reservation_id,
        });
        if include_cost {
            obj["unit_cost"] = json!(fmt4(l.unit_cost));
            obj["line_cost"] = json!(fmt2(l.line_cost));
        } else {
            strip_cost_keys(&mut obj);
        }
        lines.push(obj);
    }

    #[derive(sqlx::FromRow)]
    struct PayRow {
        id: Uuid,
        shift_id: Uuid,
        method: String,
        direction: String,
        amount: Decimal,
        tendered_amount: Decimal,
        change_amount: Decimal,
        is_simulated: bool,
        status: String,
        actor_name: String,
        idempotency_key: String,
        created_at: DateTime<Utc>,
        reversed_at: Option<DateTime<Utc>>,
    }
    let pays_raw: Vec<PayRow> = sqlx::query_as(
        "SELECT p.id, p.shift_id, p.method, p.direction, p.amount, p.tendered_amount,
                p.change_amount, p.is_simulated, p.status, u.full_name AS actor_name,
                p.idempotency_key, p.created_at, p.reversed_at
         FROM mise_pos_payments p
         JOIN mise_users u ON u.id = p.actor_id
         WHERE p.sale_id = $1 ORDER BY p.created_at ASC, p.id ASC",
    )
    .bind(id)
    .fetch_all(pool)
    .await?;

    let payments: Vec<Value> = pays_raw
        .into_iter()
        .map(|p| {
            json!({
                "id": p.id,
                "shift_id": p.shift_id,
                "method": p.method,
                "direction": p.direction,
                "amount": fmt2(p.amount),
                "tendered_amount": fmt2(p.tendered_amount),
                "change_amount": fmt2(p.change_amount),
                "is_simulated": p.is_simulated,
                "status": p.status,
                "actor_name": p.actor_name,
                "idempotency_key": p.idempotency_key,
                "created_at": p.created_at.to_rfc3339(),
                "reversed_at": p.reversed_at.map(|d| d.to_rfc3339()),
            })
        })
        .collect();

    let refunded_total: Decimal = sqlx::query_scalar(
        "SELECT COALESCE(SUM(total_amount), 0)::numeric(18,4)
         FROM mise_pos_refunds WHERE original_sale_id = $1 AND status = 'completed'",
    )
    .bind(id)
    .fetch_one(pool)
    .await?;

    let paid_total = q2(s.paid_cash + s.paid_card);
    let balance_due = q2(if s.total_amount > paid_total {
        s.total_amount - paid_total
    } else {
        ZERO
    });

    let mut obj = json!({
        "id": s.id,
        "organization": s.organization_id,
        "company": s.company_id,
        "branch": s.branch_id,
        "branch_name": s.branch_name,
        "warehouse": s.warehouse_id,
        "register": s.register_id,
        "register_code": s.register_code,
        "register_name": s.register_name,
        "shift": s.shift_id,
        "shift_number": s.shift_number,
        "cashier": s.cashier_id,
        "cashier_name": s.cashier_name,
        "number": s.number,
        "status": s.status,
        "currency": s.currency,
        "subtotal": fmt2(s.subtotal),
        "total_amount": fmt2(s.total_amount),
        "paid_cash": fmt2(s.paid_cash),
        "paid_card": fmt2(s.paid_card),
        "paid_total": fmt2(paid_total),
        "balance_due": fmt2(balance_due),
        "cash_tendered": fmt2(s.cash_tendered),
        "cash_change": fmt2(s.cash_change),
        "refunded_total": fmt2(refunded_total),
        "is_simulated_payment": s.is_simulated_payment,
        "idempotency_key": s.idempotency_key,
        "cancel_reason": s.cancel_reason,
        "notes": s.notes,
        "lines": lines,
        "payments": payments,
        "created_at": s.created_at.to_rfc3339(),
        "completed_at": s.completed_at.map(|d| d.to_rfc3339()),
        "cancelled_at": s.cancelled_at.map(|d| d.to_rfc3339()),
    });
    if include_cost {
        obj["total_cost"] = json!(fmt2(s.total_cost));
    } else {
        strip_cost_keys(&mut obj);
    }
    Ok(obj)
}

async fn fetch_refund_dto(pool: &PgPool, id: Uuid, include_cost: bool) -> AppResult<Value> {
    #[derive(sqlx::FromRow)]
    struct RefRow {
        id: Uuid,
        organization_id: Uuid,
        company_id: Uuid,
        branch_id: Uuid,
        branch_name: String,
        warehouse_id: Uuid,
        shift_id: Uuid,
        shift_number: String,
        original_sale_id: Uuid,
        original_sale_number: String,
        number: String,
        status: String,
        currency: String,
        refund_method: String,
        reason: String,
        requested_by_id: Uuid,
        requested_by_name: String,
        approved_by_id: Option<Uuid>,
        approved_by_name: Option<String>,
        total_amount: Decimal,
        total_cost_restored: Decimal,
        is_simulated_payment: bool,
        idempotency_key: String,
        created_at: DateTime<Utc>,
        completed_at: Option<DateTime<Utc>>,
    }
    let r: RefRow = sqlx::query_as(
        "SELECT rf.id, rf.organization_id, rf.company_id, rf.branch_id, b.name AS branch_name,
                rf.warehouse_id, rf.shift_id, sh.number AS shift_number,
                rf.original_sale_id, s.number AS original_sale_number,
                rf.number, rf.status, rf.currency, rf.refund_method, rf.reason,
                rf.requested_by_id, ur.full_name AS requested_by_name,
                rf.approved_by_id, ua.full_name AS approved_by_name,
                rf.total_amount, rf.total_cost_restored, rf.is_simulated_payment,
                rf.idempotency_key, rf.created_at, rf.completed_at
         FROM mise_pos_refunds rf
         JOIN mise_branches b ON b.id = rf.branch_id
         JOIN mise_pos_shifts sh ON sh.id = rf.shift_id
         JOIN mise_pos_sales s ON s.id = rf.original_sale_id
         JOIN mise_users ur ON ur.id = rf.requested_by_id
         LEFT JOIN mise_users ua ON ua.id = rf.approved_by_id
         WHERE rf.id = $1",
    )
    .bind(id)
    .fetch_one(pool)
    .await?;

    #[derive(sqlx::FromRow)]
    struct RefLineRow {
        id: Uuid,
        sale_line_id: Uuid,
        product_id: Uuid,
        variant_id: Uuid,
        sku_snap: String,
        product_name_snap: String,
        qty: Decimal,
        unit_price: Decimal,
        line_amount: Decimal,
        cost_restored: Decimal,
        stock_movement_id: Option<Uuid>,
    }
    let lines_raw: Vec<RefLineRow> = sqlx::query_as(
        "SELECT id, sale_line_id, product_id, variant_id, sku_snap, product_name_snap,
                qty, unit_price, line_amount, cost_restored, stock_movement_id
         FROM mise_pos_refund_lines WHERE refund_id = $1 ORDER BY created_at ASC, id ASC",
    )
    .bind(id)
    .fetch_all(pool)
    .await?;

    let mut lines = Vec::with_capacity(lines_raw.len());
    for l in lines_raw {
        let mut obj = json!({
            "id": l.id,
            "sale_line_id": l.sale_line_id,
            "product": l.product_id,
            "variant": l.variant_id,
            "sku": l.sku_snap,
            "product_name": l.product_name_snap,
            "qty": fmt4(l.qty),
            "unit_price": fmt2(l.unit_price),
            "line_amount": fmt2(l.line_amount),
            "stock_movement_id": l.stock_movement_id,
        });
        if include_cost {
            let allocs: Vec<(Uuid, Uuid, Decimal, Decimal, Decimal)> = sqlx::query_as(
                "SELECT source_allocation_id, source_batch_id, qty, unit_cost, total_cost
                 FROM mise_pos_refund_allocations WHERE refund_line_id = $1 ORDER BY created_at ASC, id ASC",
            )
            .bind(l.id)
            .fetch_all(pool)
            .await?;
            obj["cost_restored"] = json!(fmt2(l.cost_restored));
            obj["allocations"] = json!(allocs
                .into_iter()
                .map(|(sa, sb, q, uc, tc)| json!({
                    "source_allocation_id": sa,
                    "source_batch_id": sb,
                    "qty": fmt4(q),
                    "unit_cost": fmt4(uc),
                    "total_cost": fmt2(tc),
                }))
                .collect::<Vec<_>>());
        } else {
            strip_cost_keys(&mut obj);
        }
        lines.push(obj);
    }

    let mut obj = json!({
        "id": r.id,
        "organization": r.organization_id,
        "company": r.company_id,
        "branch": r.branch_id,
        "branch_name": r.branch_name,
        "warehouse": r.warehouse_id,
        "shift": r.shift_id,
        "shift_number": r.shift_number,
        "original_sale": r.original_sale_id,
        "original_sale_number": r.original_sale_number,
        "number": r.number,
        "status": r.status,
        "currency": r.currency,
        "refund_method": r.refund_method,
        "reason": r.reason,
        "requested_by": r.requested_by_id,
        "requested_by_name": r.requested_by_name,
        "approved_by": r.approved_by_id,
        "approved_by_name": r.approved_by_name,
        "total_amount": fmt2(r.total_amount),
        "is_simulated_payment": r.is_simulated_payment,
        "idempotency_key": r.idempotency_key,
        "lines": lines,
        "created_at": r.created_at.to_rfc3339(),
        "completed_at": r.completed_at.map(|d| d.to_rfc3339()),
    });
    if include_cost {
        obj["total_cost_restored"] = json!(fmt2(r.total_cost_restored));
    } else {
        strip_cost_keys(&mut obj);
    }
    Ok(obj)
}

// ---------- Core transaction helpers (reusable by tests & handlers) ----------

async fn release_sale_reservations_tx(
    tx: &mut Transaction<'_, Postgres>,
    sale_id: Uuid,
    actor_id: Uuid,
) -> AppResult<()> {
    let mut rows: Vec<(Uuid, Uuid, Uuid, Uuid, Decimal)> = sqlx::query_as(
        "SELECT id, location_id, product_id, variant_id, qty
         FROM mise_stock_reservations
         WHERE reference_type = 'pos_sale' AND reference_id = $1 AND status = 'active'
         ORDER BY variant_id ASC, id ASC FOR UPDATE",
    )
    .bind(sale_id.to_string())
    .fetch_all(&mut **tx)
    .await?;
    rows.sort_by_key(|r| (r.3, r.0));
    let now = Utc::now();
    for (res_id, loc_id, prod_id, var_id, qty) in rows {
        let loc = load_location_ctx_tx(tx, loc_id).await?;
        let (bal_id, _on_hand, reserved) =
            lock_or_create_balance_tx(tx, &loc, prod_id, var_id).await?;
        let new_res = q4(reserved - qty);
        sqlx::query("UPDATE mise_stock_balances SET reserved_qty=$1, updated_at=$2 WHERE id=$3")
            .bind(if new_res > ZERO { new_res } else { ZERO })
            .bind(now)
            .bind(bal_id)
            .execute(&mut **tx)
            .await?;
        sqlx::query(
            "UPDATE mise_stock_reservations
             SET status='released', released_at=$1, released_by_id=$2, updated_at=$1 WHERE id=$3",
        )
        .bind(now)
        .bind(actor_id)
        .bind(res_id)
        .execute(&mut **tx)
        .await?;
    }
    sqlx::query("UPDATE mise_pos_sale_lines SET reservation_id=NULL WHERE sale_id=$1")
        .bind(sale_id)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

/// Merge incoming cart lines by variant_id (sorted ascending for deadlock-free locking).
fn parse_and_merge_lines(body: &Value) -> AppResult<Vec<(Uuid, Decimal)>> {
    let arr = body
        .get("lines")
        .and_then(|v| v.as_array())
        .ok_or_else(|| AppError::field_error("lines", "Expected an array of cart lines."))?;
    let mut merged: BTreeMap<Uuid, Decimal> = BTreeMap::new();
    for item in arr {
        let vid_raw = item
            .get("variant_id")
            .or_else(|| item.get("variant"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let vid = parse_uuid_param(vid_raw, "variant_id")?;
        let qty = parse_qty_gt0(item.get("qty").unwrap_or(&json!("0")), "qty")?;
        merged
            .entry(vid)
            .and_modify(|q| *q = q4(*q + qty))
            .or_insert(qty);
    }
    Ok(merged.into_iter().collect())
}

#[allow(clippy::too_many_arguments)]
async fn write_sale_lines_and_reserve_tx(
    tx: &mut Transaction<'_, Postgres>,
    sale_id: Uuid,
    sale_number: &str,
    loc: &LocationCtx,
    actor_id: Uuid,
    lines: &[(Uuid, Decimal)],
) -> AppResult<Decimal> {
    let now = Utc::now();
    let mut subtotal = ZERO;
    for (vid, qty) in lines {
        #[derive(sqlx::FromRow)]
        struct VariantInfo {
            product_id: Uuid,
            company_id: Uuid,
            product_name: String,
            variant_name: String,
            sku: String,
            product_type: String,
            track_inventory: bool,
            uom_symbol: String,
            retail_price: Decimal,
            is_active: bool,
            is_archived: bool,
            product_archived: bool,
        }
        let info: Option<VariantInfo> = sqlx::query_as(
            "SELECT v.product_id, v.company_id, p.name AS product_name, v.name AS variant_name,
                    v.sku, p.product_type, p.track_inventory, u.symbol AS uom_symbol,
                    COALESCE(v.retail_price, p.retail_price)::numeric(18,4) AS retail_price,
                    v.is_active, v.is_archived, p.is_archived AS product_archived
             FROM mise_product_variants v
             JOIN mise_products p ON p.id = v.product_id
             JOIN mise_uoms u ON u.id = p.base_uom_id
             WHERE v.id = $1",
        )
        .bind(vid)
        .fetch_optional(&mut **tx)
        .await?;
        let Some(v) = info else {
            return Err(AppError::NotFound(format!("Variant {vid} not found.")));
        };
        if v.company_id != loc.company_id {
            return Err(AppError::Forbidden(
                "Variant does not belong to this register's company.".into(),
            ));
        }
        if !v.is_active || v.is_archived || v.product_archived {
            return Err(AppError::Conflict(format!(
                "Variant {} is inactive or archived.",
                v.sku
            )));
        }

        let unit_price = q2(v.retail_price);
        let line_total = q2(*qty * unit_price);
        subtotal = q2(subtotal + line_total);

        let reservation_id = if v.track_inventory {
            let (bal_id, on_hand, reserved) =
                lock_or_create_balance_tx(tx, loc, v.product_id, *vid).await?;
            let available = q4(on_hand - reserved);
            if available < *qty {
                return Err(AppError::ConflictJson(json!({
                    "code": "insufficient_stock",
                    "detail": format!("Insufficient available stock for {}. Requested={}, available={}.", v.sku, fmt4(*qty), fmt4(available)),
                    "sku": v.sku,
                    "requested_qty": fmt4(*qty),
                    "available_qty": fmt4(available),
                })));
            }
            let rid = Uuid::new_v4();
            sqlx::query(
                "UPDATE mise_stock_balances SET reserved_qty=$1, updated_at=$2 WHERE id=$3",
            )
            .bind(q4(reserved + *qty))
            .bind(now)
            .bind(bal_id)
            .execute(&mut **tx)
            .await?;
            sqlx::query(
                "INSERT INTO mise_stock_reservations
                 (id, created_at, updated_at, organization_id, company_id, branch_id, warehouse_id, location_id, product_id, variant_id,
                  qty, status, reference_type, reference_id, idempotency_key, notes, expires_at, released_at, created_by_id, released_by_id)
                 VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,$10,'active','pos_sale',$11,'',$12,NULL,NULL,$13,NULL)",
            )
            .bind(rid)
            .bind(now)
            .bind(loc.organization_id)
            .bind(loc.company_id)
            .bind(loc.branch_id)
            .bind(loc.warehouse_id)
            .bind(loc.id)
            .bind(v.product_id)
            .bind(*vid)
            .bind(*qty)
            .bind(sale_id.to_string())
            .bind(format!("POS sale {sale_number}"))
            .bind(actor_id)
            .execute(&mut **tx)
            .await?;
            Some(rid)
        } else {
            None
        };

        sqlx::query(
            "INSERT INTO mise_pos_sale_lines
             (id, created_at, updated_at, sale_id, product_id, variant_id,
              product_name_snap, variant_name_snap, sku_snap, product_type_snap,
              track_inventory_snap, uom_symbol_snap, qty, unit_price, line_total,
              unit_cost, line_cost, refunded_qty, refunded_amount, stock_movement_id, reservation_id)
             VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,0,0,0,0,NULL,$15)",
        )
        .bind(Uuid::new_v4())
        .bind(now)
        .bind(sale_id)
        .bind(v.product_id)
        .bind(*vid)
        .bind(&v.product_name)
        .bind(&v.variant_name)
        .bind(&v.sku)
        .bind(&v.product_type)
        .bind(v.track_inventory)
        .bind(&v.uom_symbol)
        .bind(*qty)
        .bind(unit_price)
        .bind(line_total)
        .bind(reservation_id)
        .execute(&mut **tx)
        .await?;
    }
    Ok(subtotal)
}

async fn complete_sale_tx(
    tx: &mut Transaction<'_, Postgres>,
    sale_id: Uuid,
    user: &AuthUser,
    idem_key: &str,
) -> AppResult<()> {
    #[derive(sqlx::FromRow)]
    struct SaleLock {
        organization_id: Uuid,
        company_id: Uuid,
        branch_id: Uuid,
        warehouse_id: Uuid,
        shift_id: Uuid,
        number: String,
        status: String,
        total_amount: Decimal,
        paid_cash: Decimal,
        paid_card: Decimal,
        complete_idempotency_key: String,
    }
    let s: SaleLock = sqlx::query_as(
        "SELECT organization_id, company_id, branch_id, warehouse_id, shift_id, number, status,
                total_amount, paid_cash, paid_card, complete_idempotency_key
         FROM mise_pos_sales WHERE id = $1 FOR UPDATE",
    )
    .bind(sale_id)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or_else(|| AppError::NotFound("POS sale not found.".into()))?;

    if s.status == "completed" {
        if !idem_key.is_empty() && s.complete_idempotency_key == idem_key {
            return Ok(());
        }
        if idem_key.is_empty() {
            return Err(AppError::Conflict("Sale is already completed.".into()));
        }
        return Err(AppError::Conflict(
            "Sale was already completed with a different idempotency key.".into(),
        ));
    }
    if s.status == "cancelled" {
        return Err(AppError::Conflict(
            "Cancelled sale cannot be completed.".into(),
        ));
    }

    let shift_status: String =
        sqlx::query_scalar("SELECT status FROM mise_pos_shifts WHERE id = $1 FOR UPDATE")
            .bind(s.shift_id)
            .fetch_one(&mut **tx)
            .await?;
    if shift_status != "open" {
        return Err(AppError::Conflict(
            "Cannot complete sale on a closed shift.".into(),
        ));
    }

    let paid_total = q2(s.paid_cash + s.paid_card);
    if paid_total != q2(s.total_amount) {
        return Err(AppError::ConflictJson(json!({
            "code": "payment_incomplete",
            "detail": format!("Payment does not match sale total. Total={}, paid={}.", fmt2(s.total_amount), fmt2(paid_total)),
            "total_amount": fmt2(s.total_amount),
            "paid_total": fmt2(paid_total),
        })));
    }

    let lines_cnt: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM mise_pos_sale_lines WHERE sale_id = $1")
            .bind(sale_id)
            .fetch_one(&mut **tx)
            .await?;
    if lines_cnt == 0 {
        return Err(AppError::BadRequest(
            "Cannot complete an empty sale.".into(),
        ));
    }

    // Check idempotency key uniqueness if another sale used it
    if !idem_key.is_empty() {
        let taken: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM mise_pos_sales WHERE organization_id=$1 AND complete_idempotency_key=$2 LIMIT 1",
        )
        .bind(s.organization_id)
        .bind(idem_key)
        .fetch_optional(&mut **tx)
        .await?;
        if let Some(other) = taken {
            if other != sale_id {
                return Err(AppError::Conflict(format!(
                    "Idempotency key '{idem_key}' was already used on another sale."
                )));
            }
        }
    }

    let main_loc_id = get_default_location_tx(tx, s.warehouse_id, "main").await?;
    let loc = load_location_ctx_tx(tx, main_loc_id).await?;

    // Sort lines by variant_id ASC for deadlock-free balance locking.
    #[allow(clippy::type_complexity)]
    let lines: Vec<(Uuid, Uuid, Uuid, String, bool, Decimal, Option<Uuid>, Decimal, bool)> = sqlx::query_as(
        "SELECT id, product_id, variant_id, sku_snap, track_inventory_snap, qty, reservation_id, line_cost, bom_pre_deducted
         FROM mise_pos_sale_lines WHERE sale_id = $1 ORDER BY variant_id ASC, id ASC FOR UPDATE",
    )
    .bind(sale_id)
    .fetch_all(&mut **tx)
    .await?;

    let now = Utc::now();
    let mut total_cost = ZERO;
    let sale_id_str = sale_id.to_string();

    for (line_id, prod_id, var_id, sku, track_inv, qty, res_id, pre_line_cost, bom_pre_deducted) in
        lines
    {
        if bom_pre_deducted {
            total_cost = q4(total_cost + pre_line_cost);
            continue;
        }
        if !track_inv {
            continue;
        }
        // Mark the line's active reservation as consumed so reserved_qty stays exact.
        let from_reserved = if let Some(rid) = res_id {
            let r_status: Option<String> = sqlx::query_scalar(
                "SELECT status FROM mise_stock_reservations WHERE id=$1 FOR UPDATE",
            )
            .bind(rid)
            .fetch_optional(&mut **tx)
            .await?;
            if r_status.as_deref() == Some("active") {
                sqlx::query(
                    "UPDATE mise_stock_reservations
                     SET status='consumed', released_at=$1, released_by_id=$2, updated_at=$1 WHERE id=$3",
                )
                .bind(now)
                .bind(user.id)
                .bind(rid)
                .execute(&mut **tx)
                .await?;
                true
            } else {
                false
            }
        } else {
            false
        };

        let mov_idem = format!("pos-sale:{line_id}:out");
        let (mov_id, unit_cost, line_cost, _) = issue_stock_fifo_tx(
            tx,
            &loc,
            prod_id,
            var_id,
            &sku,
            qty,
            "sale",
            "pos_sale",
            &sale_id_str,
            &s.number,
            &mov_idem,
            from_reserved,
            false,
            Some(now),
            &format!("POS sale {}", s.number),
            Some(user.id),
        )
        .await?;

        total_cost = q4(total_cost + line_cost);
        sqlx::query(
            "UPDATE mise_pos_sale_lines
             SET unit_cost=$1, line_cost=$2, stock_movement_id=$3, updated_at=$4 WHERE id=$5",
        )
        .bind(unit_cost)
        .bind(line_cost)
        .bind(mov_id)
        .bind(now)
        .bind(line_id)
        .execute(&mut **tx)
        .await?;
    }

    let upd = sqlx::query(
        "UPDATE mise_pos_sales
         SET status='completed', total_cost=$1, completed_at=$2, complete_idempotency_key=$3, updated_at=$2
         WHERE id=$4",
    )
    .bind(q4(total_cost))
    .bind(now)
    .bind(idem_key)
    .bind(sale_id)
    .execute(&mut **tx)
    .await;
    if let Err(e) = upd {
        if is_unique_violation(&e) && !idem_key.is_empty() {
            return Err(AppError::Conflict(format!(
                "Idempotency key '{idem_key}' was already used on another sale."
            )));
        }
        return Err(e.into());
    }

    // Strict transactional audit: if audit write fails, the entire sale completion rolls back!
    record_audit_event_tx(
        tx,
        "pos.sale_completed",
        "pos_sale",
        &sale_id_str,
        Some(user.id),
        &user.email,
        Some(s.organization_id),
        Some(s.company_id),
        Some(s.branch_id),
        json!({
            "number": s.number,
            "shift_id": s.shift_id,
            "total_amount": fmt2(s.total_amount),
            "paid_cash": fmt2(s.paid_cash),
            "paid_card": fmt2(s.paid_card),
            "is_simulated_payment": true,
        }),
    )
    .await?;

    Ok(())
}

async fn finalize_refund_tx(
    tx: &mut Transaction<'_, Postgres>,
    refund_id: Uuid,
    target_shift_id: Option<Uuid>,
    approver: &AuthUser,
    approve_idem: &str,
) -> AppResult<()> {
    #[derive(sqlx::FromRow)]
    struct RefLock {
        organization_id: Uuid,
        company_id: Uuid,
        branch_id: Uuid,
        warehouse_id: Uuid,
        shift_id: Uuid,
        original_sale_id: Uuid,
        number: String,
        status: String,
        refund_method: String,
        requested_by_id: Uuid,
        total_amount: Decimal,
        approve_idempotency_key: String,
    }
    let rf: RefLock = sqlx::query_as(
        "SELECT organization_id, company_id, branch_id, warehouse_id, shift_id, original_sale_id,
                number, status, refund_method, requested_by_id, total_amount, approve_idempotency_key
         FROM mise_pos_refunds WHERE id = $1 FOR UPDATE",
    )
    .bind(refund_id)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or_else(|| AppError::NotFound("POS refund not found.".into()))?;

    if rf.status == "completed" {
        if !approve_idem.is_empty() && rf.approve_idempotency_key == approve_idem {
            return Ok(());
        }
        return Err(AppError::Conflict("Refund is already completed.".into()));
    }
    if rf.status == "rejected" {
        return Err(AppError::Conflict(
            "Rejected refund cannot be approved.".into(),
        ));
    }

    let shift_id = target_shift_id.unwrap_or(rf.shift_id);
    let (sh_branch, sh_status): (Uuid, String) =
        sqlx::query_as("SELECT branch_id, status FROM mise_pos_shifts WHERE id=$1 FOR UPDATE")
            .bind(shift_id)
            .fetch_optional(&mut **tx)
            .await?
            .ok_or_else(|| AppError::NotFound("Shift not found.".into()))?;
    if sh_branch != rf.branch_id {
        return Err(AppError::BadRequest(
            "Refund shift must belong to the same branch as the original sale.".into(),
        ));
    }
    if sh_status != "open" {
        return Err(AppError::Conflict(
            "Target shift is closed. Open a shift before completing this refund.".into(),
        ));
    }

    let main_loc_id = get_default_location_tx(tx, rf.warehouse_id, "main").await?;
    let loc = load_location_ctx_tx(tx, main_loc_id).await?;
    let now = Utc::now();

    let ref_lines: Vec<(Uuid, Uuid, Uuid, Uuid, String, Decimal, Decimal)> = sqlx::query_as(
        "SELECT id, sale_line_id, product_id, variant_id, sku_snap, qty, line_amount
         FROM mise_pos_refund_lines WHERE refund_id = $1 ORDER BY sale_line_id ASC, id ASC FOR UPDATE",
    )
    .bind(refund_id)
    .fetch_all(&mut **tx)
    .await?;

    let mut total_restored_cost = ZERO;
    let mut total_refund_amount = ZERO;
    let ref_id_str = refund_id.to_string();

    for (rl_id, sale_line_id, prod_id, var_id, sku, req_qty, _orig_line_amt) in ref_lines {
        // Lock the original sale line to serialize concurrent/repeated refunds against it.
        #[allow(clippy::type_complexity)]
        let sl: (Decimal, Decimal, Decimal, Decimal, Decimal, bool, Option<Uuid>) = sqlx::query_as(
            "SELECT qty, unit_price, line_total, refunded_qty, refunded_amount, track_inventory_snap, stock_movement_id
             FROM mise_pos_sale_lines WHERE id=$1 AND sale_id=$2 FOR UPDATE",
        )
        .bind(sale_line_id)
        .bind(rf.original_sale_id)
        .fetch_one(&mut **tx)
        .await?;
        let (sold_qty, unit_price, line_total, already_qty, already_amt, track_inv, orig_mov_id) =
            sl;
        let remaining_qty = q4(sold_qty - already_qty);
        if req_qty > remaining_qty {
            return Err(AppError::ConflictJson(json!({
                "code": "over_refund",
                "detail": format!("Cannot refund {} of {sku}; only {} remaining.", fmt4(req_qty), fmt4(remaining_qty)),
                "sku": sku,
                "requested_qty": fmt4(req_qty),
                "remaining_qty": fmt4(remaining_qty),
            })));
        }

        // Exact final-unit money reconciliation avoids rounding drift.
        let line_amount = if req_qty == remaining_qty {
            q2(line_total - already_amt)
        } else {
            let calc = q2(req_qty * unit_price);
            let rem_amt = q2(line_total - already_amt);
            if calc > rem_amt {
                rem_amt
            } else {
                calc
            }
        };
        total_refund_amount = q2(total_refund_amount + line_amount);

        let mut line_cost_restored = ZERO;
        let mut last_ret_mov_id: Option<Uuid> = None;

        if track_inv {
            let mov_id = orig_mov_id.ok_or_else(|| {
                AppError::Conflict(format!(
                    "Original sale line for {sku} has no stock movement."
                ))
            })?;
            // Deterministic FIFO restoration order matching original consumption.
            let allocs: Vec<(Uuid, Uuid, String, Decimal, Decimal)> = sqlx::query_as(
                "SELECT a.id, a.batch_id, b.batch_number, a.qty, a.unit_cost
                 FROM mise_stock_movement_allocations a
                 JOIN mise_stock_batches b ON b.id = a.batch_id
                 WHERE a.movement_id = $1
                 ORDER BY b.received_at ASC, b.created_at ASC, b.id ASC, a.id ASC",
            )
            .bind(mov_id)
            .fetch_all(&mut **tx)
            .await?;

            let mut need = req_qty;
            for (alloc_id, batch_id, batch_num, alloc_qty, alloc_uc) in allocs {
                if need <= ZERO {
                    break;
                }
                let already_restored: Decimal = sqlx::query_scalar(
                    "SELECT COALESCE(SUM(ra.qty), 0)::numeric(18,4)
                     FROM mise_pos_refund_allocations ra
                     JOIN mise_pos_refund_lines rl ON rl.id = ra.refund_line_id
                     JOIN mise_pos_refunds r ON r.id = rl.refund_id
                     WHERE ra.source_allocation_id = $1 AND r.status = 'completed'",
                )
                .bind(alloc_id)
                .fetch_one(&mut **tx)
                .await?;
                let avail_in_alloc = q4(alloc_qty - already_restored);
                if avail_in_alloc <= ZERO {
                    continue;
                }
                let take = if avail_in_alloc < need {
                    avail_in_alloc
                } else {
                    need
                };
                let ret_idem = format!("pos-ref:{rl_id}:{alloc_id}");
                let (ret_mov_id, _, _, slice_cost) = receive_stock_with_source_tx(
                    tx,
                    &loc,
                    prod_id,
                    var_id,
                    take,
                    alloc_uc,
                    "sale_return",
                    &format!("RET-{batch_num}"),
                    None,
                    Some(now),
                    None,
                    "pos_refund",
                    &ref_id_str,
                    &rl_id.to_string(),
                    &rf.number,
                    &ret_idem,
                    &format!("Refund {}", rf.number),
                    Some(approver.id),
                )
                .await?;

                sqlx::query(
                    "INSERT INTO mise_pos_refund_allocations
                     (id, created_at, refund_line_id, source_allocation_id, source_batch_id, qty, unit_cost, total_cost)
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
                )
                .bind(Uuid::new_v4())
                .bind(now)
                .bind(rl_id)
                .bind(alloc_id)
                .bind(batch_id)
                .bind(take)
                .bind(alloc_uc)
                .bind(slice_cost)
                .execute(&mut **tx)
                .await?;

                last_ret_mov_id = Some(ret_mov_id);
                line_cost_restored = q4(line_cost_restored + slice_cost);
                need = q4(need - take);
            }
            if need > ZERO {
                return Err(AppError::Conflict(format!(
                    "Original FIFO allocation shortfall for {sku}; remaining={need}."
                )));
            }
        }

        sqlx::query(
            "UPDATE mise_pos_sale_lines
             SET refunded_qty = refunded_qty + $1, refunded_amount = refunded_amount + $2, updated_at = $3
             WHERE id = $4",
        )
        .bind(req_qty)
        .bind(line_amount)
        .bind(now)
        .bind(sale_line_id)
        .execute(&mut **tx)
        .await?;

        sqlx::query(
            "UPDATE mise_pos_refund_lines
             SET line_amount=$1, cost_restored=$2, stock_movement_id=$3 WHERE id=$4",
        )
        .bind(line_amount)
        .bind(line_cost_restored)
        .bind(last_ret_mov_id)
        .bind(rl_id)
        .execute(&mut **tx)
        .await?;

        total_restored_cost = q4(total_restored_cost + line_cost_restored);
    }

    // Record outgoing simulated payment in the refund's open shift.
    if total_refund_amount > ZERO {
        let pay_idem = format!("pos-ref-pay:{refund_id}");
        sqlx::query(
            "INSERT INTO mise_pos_payments
             (id, created_at, organization_id, company_id, branch_id, shift_id, sale_id, refund_id,
              method, direction, amount, tendered_amount, change_amount, is_simulated, status, actor_id, idempotency_key)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,'out',$10,$10,0,true,'confirmed',$11,$12)",
        )
        .bind(Uuid::new_v4())
        .bind(now)
        .bind(rf.organization_id)
        .bind(rf.company_id)
        .bind(rf.branch_id)
        .bind(shift_id)
        .bind(rf.original_sale_id)
        .bind(refund_id)
        .bind(&rf.refund_method)
        .bind(total_refund_amount)
        .bind(approver.id)
        .bind(&pay_idem)
        .execute(&mut **tx)
        .await?;
    }

    let upd = sqlx::query(
        "UPDATE mise_pos_refunds
         SET status='completed', shift_id=$1, approved_by_id=$2, total_amount=$3,
             total_cost_restored=$4, approve_idempotency_key=$5, completed_at=$6, updated_at=$6
         WHERE id=$7",
    )
    .bind(shift_id)
    .bind(approver.id)
    .bind(total_refund_amount)
    .bind(q4(total_restored_cost))
    .bind(approve_idem)
    .bind(now)
    .bind(refund_id)
    .execute(&mut **tx)
    .await;
    if let Err(e) = upd {
        if is_unique_violation(&e) && !approve_idem.is_empty() {
            return Err(AppError::Conflict(format!(
                "Idempotency key '{approve_idem}' was already used on another refund."
            )));
        }
        return Err(e.into());
    }

    let action = if rf.requested_by_id == approver.id {
        "pos.refund_completed"
    } else {
        "pos.refund_approved"
    };
    record_audit_event_tx(
        tx,
        action,
        "pos_refund",
        &ref_id_str,
        Some(approver.id),
        &approver.email,
        Some(rf.organization_id),
        Some(rf.company_id),
        Some(rf.branch_id),
        json!({
            "number": rf.number,
            "original_sale_id": rf.original_sale_id,
            "shift_id": shift_id,
            "refund_method": rf.refund_method,
            "total_amount": fmt2(total_refund_amount),
            "requested_by_id": rf.requested_by_id,
            "approved_by_id": approver.id,
            "orig_total_amount": fmt2(rf.total_amount),
            "is_simulated_payment": true,
        }),
    )
    .await?;

    Ok(())
}

// ---------- HTTP Handlers: Registers ----------

#[derive(Debug, Deserialize)]
pub struct BranchQuery {
    pub branch_id: Option<String>,
    pub register_id: Option<String>,
    pub status: Option<String>,
    pub search: Option<String>,
    pub page: Option<i64>,
    pub page_size: Option<i64>,
}

pub async fn registers_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<BranchQuery>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let branch_ids = scoped_branch_ids(&state, &user, "pos.sell", q.branch_id.as_deref()).await?;
    if branch_ids.is_empty() {
        return Ok(Json(json!([])));
    }
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM mise_pos_registers
         WHERE branch_id = ANY($1) AND is_active = true ORDER BY code ASC",
    )
    .bind(&branch_ids)
    .fetch_all(&state.pool)
    .await?;
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        out.push(fetch_register_dto(&state.pool, id).await?);
    }
    Ok(Json(Value::Array(out)))
}

pub async fn registers_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let branch_id = parse_uuid_param(&opt_str(&body, "branch_id"), "branch_id")?;
    let scope = assert_branch_access(&state.pool, &user, branch_id).await?;
    let can_manage = user_has_permission(
        &state.pool,
        user.id,
        "branch.manage",
        Some(scope.organization_id),
        Some(branch_id),
    )
    .await?
        || user_has_permission(
            &state.pool,
            user.id,
            "admin.settings",
            Some(scope.organization_id),
            None,
        )
        .await?;
    if !can_manage {
        return Err(AppError::Forbidden(
            "Creating POS registers requires branch.manage or admin.settings.".into(),
        ));
    }
    let code = opt_str(&body, "code").to_ascii_uppercase();
    let name = opt_str(&body, "name");
    if code.is_empty() {
        return Err(AppError::field_error("code", "This field is required."));
    }
    if name.is_empty() {
        return Err(AppError::field_error("name", "This field is required."));
    }
    let wh_id = if let Some(raw) = body
        .get("warehouse_id")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        let wid = parse_uuid_param(raw, "warehouse_id")?;
        let wb: Option<Uuid> = sqlx::query_scalar(
            "SELECT branch_id FROM mise_warehouses WHERE id=$1 AND is_active=true",
        )
        .bind(wid)
        .fetch_optional(&state.pool)
        .await?;
        if wb != Some(branch_id) {
            return Err(AppError::BadRequest(
                "Warehouse must belong to the register branch.".into(),
            ));
        }
        wid
    } else {
        sqlx::query_scalar(
            "SELECT id FROM mise_warehouses WHERE branch_id=$1 AND is_active=true ORDER BY is_default DESC, code ASC LIMIT 1",
        )
        .bind(branch_id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| AppError::BadRequest("No active warehouse found for this branch.".into()))?
    };

    let mut tx = state.pool.begin().await?;
    let id = Uuid::new_v4();
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO mise_pos_registers
         (id, created_at, updated_at, organization_id, company_id, branch_id, warehouse_id, code, name, is_active)
         VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,true)",
    )
    .bind(id)
    .bind(now)
    .bind(scope.organization_id)
    .bind(scope.company_id)
    .bind(branch_id)
    .bind(wh_id)
    .bind(&code)
    .bind(&name)
    .execute(&mut *tx)
    .await
    .map_err(|e| AppError::from_sqlx_with_conflict(e, "Register code already exists in this branch."))?;
    record_audit_event_tx(
        &mut tx,
        "pos.register_created",
        "pos_register",
        &id.to_string(),
        Some(user.id),
        &user.email,
        Some(scope.organization_id),
        Some(scope.company_id),
        Some(branch_id),
        json!({ "code": code, "name": name }),
    )
    .await?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(fetch_register_dto(&state.pool, id).await?),
    ))
}

// ---------- HTTP Handler: POS Catalog (zero cost exposure, live MAIN availability) ----------

#[derive(Debug, Deserialize)]
pub struct PosCatalogQuery {
    pub register_id: Option<String>,
    pub branch_id: Option<String>,
    pub search: Option<String>,
    pub category_id: Option<String>,
    pub include_ingredients: Option<bool>,
    pub page: Option<i64>,
    pub page_size: Option<i64>,
}

pub async fn pos_catalog(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<PosCatalogQuery>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let (company_id, wh_id) = if let Some(raw) = q.register_id.as_deref().filter(|s| !s.is_empty())
    {
        let rid = parse_uuid_param(raw, "register_id")?;
        let (bid, cid, wid): (Uuid, Uuid, Uuid) = sqlx::query_as(
            "SELECT branch_id, company_id, warehouse_id FROM mise_pos_registers WHERE id=$1 AND is_active=true",
        )
        .bind(rid)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| AppError::NotFound("POS register not found.".into()))?;
        require_branch_perm(&state, &user, bid, "pos.sell").await?;
        (cid, wid)
    } else if let Some(raw) = q.branch_id.as_deref().filter(|s| !s.is_empty()) {
        let bid = parse_uuid_param(raw, "branch_id")?;
        let scope = require_branch_perm(&state, &user, bid, "pos.sell").await?;
        let wid: Uuid = sqlx::query_scalar(
            "SELECT id FROM mise_warehouses WHERE branch_id=$1 AND is_active=true ORDER BY is_default DESC, code ASC LIMIT 1",
        )
        .bind(bid)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| AppError::BadRequest("No active warehouse in branch.".into()))?;
        (scope.company_id, wid)
    } else {
        return Err(AppError::BadRequest(
            "register_id or branch_id is required.".into(),
        ));
    };

    let main_loc_id: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM mise_stock_locations WHERE warehouse_id=$1 AND location_type='main' AND is_active=true ORDER BY is_default DESC LIMIT 1",
    )
    .bind(wh_id)
    .fetch_optional(&state.pool)
    .await?;

    let page = q.page.unwrap_or(1).max(1);
    let page_size = q.page_size.unwrap_or(40).clamp(1, 100);
    let offset = (page - 1) * page_size;
    let search = q.search.as_deref().unwrap_or("").trim().to_string();
    let include_ingredients = q.include_ingredients.unwrap_or(false);
    let filter_category_id = q
        .category_id
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(|s| parse_uuid_param(s, "category_id"))
        .transpose()?;

    let push_filters = |qb: &mut QueryBuilder<'_, Postgres>| {
        qb.push(" WHERE v.company_id = ")
            .push_bind(company_id)
            .push(" AND v.is_archived = false AND v.is_active = true AND p.is_archived = false AND p.is_active = true");
        if !include_ingredients {
            qb.push(" AND p.product_type NOT IN ('ingredient', 'semi_finished')");
        }
        if let Some(cid) = filter_category_id {
            qb.push(" AND p.category_id = ").push_bind(cid);
        }
        if !search.is_empty() {
            let pat = format!("%{search}%");
            qb.push(" AND v.id IN (")
                .push("SELECT v2.id FROM mise_product_variants v2 WHERE v2.company_id = ")
                .push_bind(company_id)
                .push(" AND (v2.sku ILIKE ")
                .push_bind(pat.clone())
                .push(" OR v2.name ILIKE ")
                .push_bind(pat.clone())
                .push(") UNION SELECT v2.id FROM mise_product_variants v2 JOIN mise_products p2 ON p2.id = v2.product_id WHERE p2.company_id = ")
                .push_bind(company_id)
                .push(" AND (p2.name ILIKE ")
                .push_bind(pat.clone())
                .push(" OR p2.sku ILIKE ")
                .push_bind(pat.clone())
                .push(") UNION SELECT v2.id FROM mise_product_variants v2 JOIN mise_barcodes bc ON bc.product_id = v2.product_id AND (bc.variant_id = v2.id OR bc.variant_id IS NULL) WHERE bc.company_id = ")
                .push_bind(company_id)
                .push(" AND bc.code ILIKE ")
                .push_bind(pat)
                .push(")");
        }
    };

    let mut cqb = QueryBuilder::<Postgres>::new(
        "SELECT COUNT(*) FROM mise_product_variants v JOIN mise_products p ON p.id = v.product_id",
    );
    push_filters(&mut cqb);
    let total: i64 = cqb.build_query_scalar().fetch_one(&state.pool).await?;

    #[derive(sqlx::FromRow)]
    struct Row {
        id: Uuid,
        product_id: Uuid,
        product_name: String,
        variant_name: String,
        sku: String,
        product_type: String,
        category_id: Option<Uuid>,
        category_name_i18n: Option<Value>,
        track_inventory: bool,
        uom_symbol: String,
        retail_price: Decimal,
        on_hand_qty: Decimal,
        reserved_qty: Decimal,
    }
    let mut qb = QueryBuilder::<Postgres>::new(
        "SELECT v.id, v.product_id, p.name AS product_name, v.name AS variant_name, v.sku,
                p.product_type, p.category_id, cat.name_i18n AS category_name_i18n,
                p.track_inventory, u.symbol AS uom_symbol,
                COALESCE(v.retail_price, p.retail_price)::numeric(18,4) AS retail_price,
                COALESCE(sb.on_hand_qty, 0)::numeric(18,4) AS on_hand_qty,
                COALESCE(sb.reserved_qty, 0)::numeric(18,4) AS reserved_qty
         FROM mise_product_variants v
         JOIN mise_products p ON p.id = v.product_id
         LEFT JOIN mise_catalog_categories cat ON cat.id = p.category_id
         JOIN mise_uoms u ON u.id = p.base_uom_id
         LEFT JOIN mise_stock_balances sb ON sb.variant_id = v.id AND sb.location_id = ",
    );
    qb.push_bind(main_loc_id);
    push_filters(&mut qb);
    qb.push(
        " ORDER BY (CASE WHEN p.product_type = 'dish' OR NOT p.track_inventory OR COALESCE(sb.on_hand_qty, 0) > 0 THEN 0 ELSE 1 END) ASC, cat.sort_order ASC NULLS LAST, p.name ASC, v.sku ASC LIMIT ",
    )
    .push_bind(page_size)
    .push(" OFFSET ")
    .push_bind(offset);

    let rows: Vec<Row> = qb.build_query_as().fetch_all(&state.pool).await?;
    let var_ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
    let prod_ids: Vec<Uuid> = rows.iter().map(|r| r.product_id).collect();
    let mut bc_map: HashMap<Uuid, Vec<String>> = HashMap::new();
    let mut mod_groups_by_product: HashMap<Uuid, Vec<Value>> = HashMap::new();
    type RecipeSummaryMap = HashMap<(Uuid, Option<Uuid>), (Uuid, String, Option<i64>)>;
    let mut recipe_by_variant_or_prod: RecipeSummaryMap = HashMap::new();

    if !prod_ids.is_empty() {
        let bc_rows: Vec<(Uuid, Option<Uuid>, String)> = sqlx::query_as(
            "SELECT product_id, variant_id, code FROM mise_barcodes
             WHERE is_active = true AND product_id = ANY($1) AND (variant_id = ANY($2) OR variant_id IS NULL)
             ORDER BY is_primary DESC, code ASC",
        )
        .bind(&prod_ids)
        .bind(&var_ids)
        .fetch_all(&state.pool)
        .await?;
        for r in &rows {
            let mut codes = Vec::new();
            for (pid, vid, code) in &bc_rows {
                if *pid == r.product_id
                    && (vid.is_none() || *vid == Some(r.id))
                    && !codes.contains(code)
                {
                    codes.push(code.clone());
                }
            }
            bc_map.insert(r.id, codes);
        }

        // Batched modifier groups & modifiers (zero N+1)
        #[derive(sqlx::FromRow)]
        struct ModGroupRow {
            product_id: Uuid,
            group_id: Uuid,
            code: String,
            name_i18n: Value,
            selection_mode: String,
            min_select: i32,
            max_select: i32,
        }
        let mg_rows: Vec<ModGroupRow> = sqlx::query_as(
            "SELECT pmg.product_id, g.id AS group_id, g.code, g.name_i18n, g.selection_mode, g.min_select, g.max_select
             FROM mise_product_modifier_groups pmg
             JOIN mise_modifier_groups g ON g.id = pmg.modifier_group_id
             WHERE pmg.product_id = ANY($1) AND g.is_active = true
             ORDER BY pmg.sort_order ASC, g.sort_order ASC, g.code ASC",
        )
        .bind(&prod_ids)
        .fetch_all(&state.pool)
        .await?;
        if !mg_rows.is_empty() {
            let gids: Vec<Uuid> = mg_rows.iter().map(|g| g.group_id).collect();
            #[derive(sqlx::FromRow)]
            struct ModRow {
                id: Uuid,
                group_id: Uuid,
                code: String,
                name_i18n: Value,
                price_delta: Decimal,
                is_default: bool,
            }
            let m_rows: Vec<ModRow> = sqlx::query_as(
                "SELECT id, group_id, code, name_i18n, price_delta, is_default
                 FROM mise_modifiers
                 WHERE group_id = ANY($1) AND is_active = true
                 ORDER BY sort_order ASC, code ASC",
            )
            .bind(&gids)
            .fetch_all(&state.pool)
            .await?;
            let mut mods_by_group: HashMap<Uuid, Vec<Value>> = HashMap::new();
            for m in m_rows {
                mods_by_group.entry(m.group_id).or_default().push(json!({
                    "id": m.id,
                    "code": m.code,
                    "name_i18n": m.name_i18n,
                    "price_delta": fmt2(m.price_delta),
                    "is_default": m.is_default,
                }));
            }
            for g in mg_rows {
                let mods = mods_by_group.get(&g.group_id).cloned().unwrap_or_default();
                mod_groups_by_product
                    .entry(g.product_id)
                    .or_default()
                    .push(json!({
                        "id": g.group_id,
                        "code": g.code,
                        "name_i18n": g.name_i18n,
                        "selection_mode": g.selection_mode,
                        "min_select": g.min_select,
                        "max_select": g.max_select,
                        "modifiers": mods,
                    }));
            }
        }

        // Batched active recipes + estimated available portions from MAIN warehouse stock
        let rec_rows: Vec<(Uuid, Uuid, Option<Uuid>, String)> = sqlx::query_as(
            "SELECT id, product_id, variant_id, prep_station
             FROM mise_recipes
             WHERE product_id = ANY($1) AND is_active = true
             ORDER BY version DESC",
        )
        .bind(&prod_ids)
        .fetch_all(&state.pool)
        .await?;
        if !rec_rows.is_empty() {
            let rec_ids: Vec<Uuid> = rec_rows.iter().map(|r| r.0).collect();
            let rl_rows: Vec<(Uuid, Decimal, Decimal, Decimal)> = sqlx::query_as(
                "SELECT rl.recipe_id, rl.qty,
                        COALESCE(sb.on_hand_qty, 0)::numeric(18,4),
                        COALESCE(sb.reserved_qty, 0)::numeric(18,4)
                 FROM mise_recipe_lines rl
                 JOIN mise_product_variants iv ON iv.id = rl.ingredient_variant_id
                 JOIN mise_products ip ON ip.id = iv.product_id
                 LEFT JOIN mise_stock_balances sb ON sb.variant_id = rl.ingredient_variant_id AND sb.location_id = $2
                 WHERE rl.recipe_id = ANY($1) AND rl.applies_on_order_type IS NULL AND ip.track_inventory = true",
            )
            .bind(&rec_ids)
            .bind(main_loc_id)
            .fetch_all(&state.pool)
            .await?;
            let mut min_portions_by_rec: HashMap<Uuid, i64> = HashMap::new();
            for (rid, req_qty, on_hand, reserved) in rl_rows {
                if req_qty > ZERO {
                    let avail = (on_hand - reserved).max(ZERO);
                    let p = (avail / req_qty)
                        .floor()
                        .to_string()
                        .parse::<i64>()
                        .unwrap_or(0);
                    min_portions_by_rec
                        .entry(rid)
                        .and_modify(|cur| {
                            if p < *cur {
                                *cur = p;
                            }
                        })
                        .or_insert(p);
                }
            }
            for (rid, pid, vid, station) in rec_rows {
                recipe_by_variant_or_prod.entry((pid, vid)).or_insert((
                    rid,
                    station,
                    min_portions_by_rec.get(&rid).copied(),
                ));
            }
        }
    }

    let search_lower = search.to_ascii_lowercase();
    let results: Vec<Value> = rows
        .into_iter()
        .map(|r| {
            let barcodes = bc_map.remove(&r.id).unwrap_or_default();
            let exact = !search_lower.is_empty()
                && (r.sku.to_ascii_lowercase() == search_lower
                    || barcodes
                        .iter()
                        .any(|b| b.to_ascii_lowercase() == search_lower));
            let available = q4(r.on_hand_qty - r.reserved_qty);
            let rec_info = recipe_by_variant_or_prod
                .get(&(r.product_id, Some(r.id)))
                .or_else(|| recipe_by_variant_or_prod.get(&(r.product_id, None)));
            let mod_groups = mod_groups_by_product
                .get(&r.product_id)
                .cloned()
                .unwrap_or_default();
            json!({
                "variant_id": r.id,
                "product_id": r.product_id,
                "product_name": r.product_name,
                "variant_name": r.variant_name,
                "sku": r.sku,
                "barcodes": barcodes,
                "exact_match": exact,
                "product_type": r.product_type,
                "category_id": r.category_id,
                "category_name_i18n": r.category_name_i18n,
                "track_inventory": r.track_inventory,
                "uom_symbol": r.uom_symbol,
                "retail_price": fmt2(r.retail_price),
                "on_hand_qty": if r.track_inventory { Some(fmt4(r.on_hand_qty)) } else { None },
                "available_qty": if r.track_inventory { Some(fmt4(available)) } else { None },
                "has_recipe": rec_info.is_some(),
                "prep_station": rec_info.map(|x| x.1.as_str()).unwrap_or("doner"),
                "available_portions": rec_info.and_then(|x| x.2),
                "modifier_groups": mod_groups,
            })
        })
        .collect();

    Ok(Json(paginated_response(
        total,
        page,
        page_size,
        results,
        "/api/v1/pos/catalog/",
    )))
}

// ---------- HTTP Handlers: Shifts ----------

pub async fn shifts_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<BranchQuery>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let branch_ids = scoped_branch_ids(&state, &user, "pos.sell", q.branch_id.as_deref()).await?;
    let page = q.page.unwrap_or(1).max(1);
    let page_size = q.page_size.unwrap_or(30).clamp(1, 100);
    let offset = (page - 1) * page_size;
    if branch_ids.is_empty() {
        return Ok(Json(paginated_response(
            0,
            page,
            page_size,
            vec![],
            "/api/v1/pos/shifts/",
        )));
    }

    let reg_filter = q
        .register_id
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(|s| parse_uuid_param(s, "register_id"))
        .transpose()?;
    let status_filter = q.status.as_deref().filter(|s| !s.is_empty());

    let mut cqb = QueryBuilder::<Postgres>::new(
        "SELECT COUNT(*) FROM mise_pos_shifts WHERE branch_id = ANY(",
    );
    cqb.push_bind(branch_ids.clone()).push(")");
    if let Some(rid) = reg_filter {
        cqb.push(" AND register_id = ").push_bind(rid);
    }
    if let Some(st) = status_filter {
        cqb.push(" AND status = ").push_bind(st);
    }
    let total: i64 = cqb.build_query_scalar().fetch_one(&state.pool).await?;

    let mut qb =
        QueryBuilder::<Postgres>::new("SELECT id FROM mise_pos_shifts WHERE branch_id = ANY(");
    qb.push_bind(branch_ids).push(")");
    if let Some(rid) = reg_filter {
        qb.push(" AND register_id = ").push_bind(rid);
    }
    if let Some(st) = status_filter {
        qb.push(" AND status = ").push_bind(st);
    }
    qb.push(" ORDER BY opened_at DESC LIMIT ")
        .push_bind(page_size)
        .push(" OFFSET ")
        .push_bind(offset);
    let ids: Vec<Uuid> = qb.build_query_scalar().fetch_all(&state.pool).await?;

    let mut results = Vec::with_capacity(ids.len());
    for id in ids {
        results.push(fetch_shift_dto(&state.pool, id).await?);
    }
    Ok(Json(paginated_response(
        total,
        page,
        page_size,
        results,
        "/api/v1/pos/shifts/",
    )))
}

pub async fn shifts_active(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<BranchQuery>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let rid = parse_uuid_param(q.register_id.as_deref().unwrap_or(""), "register_id")?;
    let bid: Uuid = sqlx::query_scalar("SELECT branch_id FROM mise_pos_registers WHERE id=$1")
        .bind(rid)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| AppError::NotFound("POS register not found.".into()))?;
    require_branch_perm(&state, &user, bid, "pos.sell").await?;
    let active_id: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM mise_pos_shifts WHERE register_id=$1 AND status='open' LIMIT 1",
    )
    .bind(rid)
    .fetch_optional(&state.pool)
    .await?;
    match active_id {
        Some(id) => Ok(Json(
            json!({ "shift": fetch_shift_dto(&state.pool, id).await? }),
        )),
        None => Ok(Json(json!({ "shift": null }))),
    }
}

pub async fn shifts_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let sid = parse_uuid_param(&id, "id")?;
    let bid: Uuid = sqlx::query_scalar("SELECT branch_id FROM mise_pos_shifts WHERE id=$1")
        .bind(sid)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| AppError::NotFound("POS shift not found.".into()))?;
    require_branch_perm(&state, &user, bid, "pos.sell").await?;
    Ok(Json(fetch_shift_dto(&state.pool, sid).await?))
}

pub async fn shifts_open(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let reg_id = parse_uuid_param(&opt_str(&body, "register_id"), "register_id")?;
    let (org_id, comp_id, branch_id, wh_id, cur): (Uuid, Uuid, Uuid, Uuid, String) =
        sqlx::query_as(
            "SELECT r.organization_id, r.company_id, r.branch_id, r.warehouse_id, c.currency
         FROM mise_pos_registers r JOIN mise_companies c ON c.id = r.company_id
         WHERE r.id=$1 AND r.is_active=true",
        )
        .bind(reg_id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| AppError::NotFound("POS register not found.".into()))?;
    let scope = require_branch_perm(&state, &user, branch_id, "pos.sell").await?;
    let opening_float = parse_money_ge0(&body, "opening_float", true)?;
    let idem = opt_str(&body, "idempotency_key");

    let mut tx = state.pool.begin().await?;
    if !idem.is_empty() {
        let existing: Option<(Uuid, Uuid, Decimal)> = sqlx::query_as(
            "SELECT id, register_id, opening_float FROM mise_pos_shifts
             WHERE organization_id=$1 AND open_idempotency_key=$2 LIMIT 1",
        )
        .bind(org_id)
        .bind(&idem)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some((eid, erid, efloat)) = existing {
            if erid != reg_id || q2(efloat) != opening_float {
                return Err(AppError::Conflict(format!(
                    "Idempotency key '{idem}' was already used to open a different shift."
                )));
            }
            tx.commit().await?;
            return Ok((
                StatusCode::OK,
                Json(fetch_shift_dto(&state.pool, eid).await?),
            ));
        }
    }

    let already_open: Option<(Uuid, String, Decimal)> = sqlx::query_as(
        "SELECT id, open_idempotency_key, opening_float
         FROM mise_pos_shifts WHERE register_id=$1 AND status='open' LIMIT 1",
    )
    .bind(reg_id)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some((open_id, open_idem, open_float)) = already_open {
        if !idem.is_empty() && open_idem == idem {
            if q2(open_float) != opening_float {
                return Err(AppError::Conflict(format!(
                    "Idempotency key '{idem}' was already used to open a different shift."
                )));
            }
            tx.commit().await?;
            return Ok((
                StatusCode::OK,
                Json(fetch_shift_dto(&state.pool, open_id).await?),
            ));
        }
        return Err(AppError::ConflictJson(json!({
            "code": "shift_already_open",
            "detail": "This register already has an open shift.",
            "active_shift_id": open_id,
        })));
    }

    let id = Uuid::new_v4();
    let number = gen_doc_number("SHF");
    let now = Utc::now();
    let ins = sqlx::query(
        "INSERT INTO mise_pos_shifts
         (id, created_at, updated_at, organization_id, company_id, branch_id, warehouse_id, register_id,
          opened_by_id, number, status, currency, opening_float, open_idempotency_key, opened_at)
         VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,'open',$10,$11,$12,$2)",
    )
    .bind(id)
    .bind(now)
    .bind(org_id)
    .bind(comp_id)
    .bind(branch_id)
    .bind(wh_id)
    .bind(reg_id)
    .bind(user.id)
    .bind(&number)
    .bind(&cur)
    .bind(opening_float)
    .bind(&idem)
    .execute(&mut *tx)
    .await;
    if let Err(e) = ins {
        if is_unique_violation(&e) {
            let _ = tx.rollback().await;
            if !idem.is_empty() {
                let existing: Option<(Uuid, Uuid, Decimal)> = sqlx::query_as(
                    "SELECT id, register_id, opening_float FROM mise_pos_shifts
                     WHERE organization_id=$1 AND open_idempotency_key=$2 LIMIT 1",
                )
                .bind(org_id)
                .bind(&idem)
                .fetch_optional(&state.pool)
                .await?;
                if let Some((eid, erid, efloat)) = existing {
                    if erid != reg_id || q2(efloat) != opening_float {
                        return Err(AppError::Conflict(format!(
                            "Idempotency key '{idem}' was already used to open a different shift."
                        )));
                    }
                    return Ok((
                        StatusCode::OK,
                        Json(fetch_shift_dto(&state.pool, eid).await?),
                    ));
                }
            }
            if let Some(open_id) = sqlx::query_scalar::<_, Uuid>(
                "SELECT id FROM mise_pos_shifts WHERE register_id=$1 AND status='open' LIMIT 1",
            )
            .bind(reg_id)
            .fetch_optional(&state.pool)
            .await?
            {
                return Err(AppError::ConflictJson(json!({
                    "code": "shift_already_open",
                    "detail": "This register already has an open shift.",
                    "active_shift_id": open_id,
                })));
            }
            return Err(AppError::Conflict(
                "This register already has an open shift or idempotency key collision.".into(),
            ));
        }
        return Err(e.into());
    }

    record_audit_event_tx(
        &mut tx,
        "pos.shift_opened",
        "pos_shift",
        &id.to_string(),
        Some(user.id),
        &user.email,
        Some(scope.organization_id),
        Some(scope.company_id),
        Some(scope.id),
        json!({ "number": number, "register_id": reg_id, "opening_float": fmt2(opening_float) }),
    )
    .await?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(fetch_shift_dto(&state.pool, id).await?),
    ))
}

pub async fn shifts_close(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let sid = parse_uuid_param(&id, "id")?;
    let bid: Uuid = sqlx::query_scalar("SELECT branch_id FROM mise_pos_shifts WHERE id=$1")
        .bind(sid)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| AppError::NotFound("POS shift not found.".into()))?;
    let scope = require_branch_perm(&state, &user, bid, "pos.sell").await?;
    let counted_cash = parse_money_ge0(&body, "counted_cash", false)?;
    let note = opt_str(&body, "discrepancy_note");
    let idem = opt_str(&body, "idempotency_key");

    let mut tx = state.pool.begin().await?;
    #[allow(clippy::type_complexity)]
    let (status, opening_float, prev_counted, prev_note, prev_idem, number): (
        String,
        Decimal,
        Option<Decimal>,
        String,
        String,
        String,
    ) = sqlx::query_as(
        "SELECT status, opening_float, counted_cash, discrepancy_note, close_idempotency_key, number
         FROM mise_pos_shifts WHERE id=$1 FOR UPDATE",
    )
    .bind(sid)
    .fetch_one(&mut *tx)
    .await?;

    if status == "closed" {
        if !idem.is_empty() && prev_idem == idem {
            if prev_counted.map(q2) != Some(counted_cash) || prev_note != note {
                return Err(AppError::Conflict(
                    "Idempotency key was already used to close this shift with different figures."
                        .into(),
                ));
            }
            tx.commit().await?;
            return Ok(Json(fetch_shift_dto(&state.pool, sid).await?));
        }
        return Err(AppError::Conflict(
            "Shift is already closed and immutable.".into(),
        ));
    }

    let totals = compute_shift_totals_tx(&mut tx, sid, opening_float).await?;
    if totals.open_draft_sales_count > 0 {
        return Err(AppError::ConflictJson(json!({
            "code": "open_draft_sales",
            "detail": format!("Cannot close shift with {} open draft sale(s). Complete or cancel them first.", totals.open_draft_sales_count),
            "open_draft_sales_count": totals.open_draft_sales_count,
        })));
    }
    if totals.unsettled_sales_count > 0 {
        return Err(AppError::ConflictJson(json!({
            "code": "unsettled_sales",
            "detail": format!("Cannot close shift with {} partially paid sale(s). Complete or cancel them first.", totals.unsettled_sales_count),
            "unsettled_sales_count": totals.unsettled_sales_count,
        })));
    }
    if totals.pending_refunds_count > 0 {
        return Err(AppError::ConflictJson(json!({
            "code": "pending_refunds",
            "detail": format!("Cannot close shift with {} pending refund approval(s).", totals.pending_refunds_count),
            "pending_refunds_count": totals.pending_refunds_count,
        })));
    }

    let discrepancy = q2(counted_cash - totals.expected_cash);
    if discrepancy != ZERO && note.is_empty() {
        return Err(AppError::ConflictJson(json!({
            "code": "discrepancy_note_required",
            "detail": "Explanation note is required when counted cash differs from expected cash.",
            "expected_cash": fmt2(totals.expected_cash),
            "counted_cash": fmt2(counted_cash),
            "cash_discrepancy": fmt2(discrepancy),
        })));
    }

    let now = Utc::now();
    let upd = sqlx::query(
        "UPDATE mise_pos_shifts
         SET status='closed', closed_by_id=$1, expected_cash=$2, counted_cash=$3,
             cash_discrepancy=$4, discrepancy_note=$5, close_idempotency_key=$6, closed_at=$7, updated_at=$7
         WHERE id=$8",
    )
    .bind(user.id)
    .bind(totals.expected_cash)
    .bind(counted_cash)
    .bind(discrepancy)
    .bind(&note)
    .bind(&idem)
    .bind(now)
    .bind(sid)
    .execute(&mut *tx)
    .await;
    if let Err(e) = upd {
        if is_unique_violation(&e) && !idem.is_empty() {
            let _ = tx.rollback().await;
            return Err(AppError::Conflict(format!(
                "Idempotency key '{idem}' was already used to close another shift."
            )));
        }
        return Err(e.into());
    }

    record_audit_event_tx(
        &mut tx,
        "pos.shift_closed",
        "pos_shift",
        &sid.to_string(),
        Some(user.id),
        &user.email,
        Some(scope.organization_id),
        Some(scope.company_id),
        Some(scope.id),
        json!({
            "number": number,
            "expected_cash": fmt2(totals.expected_cash),
            "counted_cash": fmt2(counted_cash),
            "cash_discrepancy": fmt2(discrepancy),
            "discrepancy_note": note,
            "card_net": fmt2(totals.card_net),
            "net_sales": fmt2(totals.net_sales),
        }),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(fetch_shift_dto(&state.pool, sid).await?))
}

// ---------- HTTP Handlers: Sales ----------

pub async fn sales_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<BranchQuery>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let branch_ids = scoped_branch_ids(&state, &user, "pos.sell", q.branch_id.as_deref()).await?;
    let page = q.page.unwrap_or(1).max(1);
    let page_size = q.page_size.unwrap_or(30).clamp(1, 100);
    let offset = (page - 1) * page_size;
    if branch_ids.is_empty() {
        return Ok(Json(paginated_response(
            0,
            page,
            page_size,
            vec![],
            "/api/v1/pos/sales/",
        )));
    }

    let status_filter = q
        .status
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let search = q.search.as_deref().unwrap_or("").trim().to_string();

    let push_f = |qb: &mut QueryBuilder<'_, Postgres>| {
        qb.push(" WHERE s.branch_id = ANY(")
            .push_bind(branch_ids.clone())
            .push(")");
        if let Some(ref st) = status_filter {
            qb.push(" AND s.status = ").push_bind(st.clone());
        }
        if !search.is_empty() {
            let pat = format!("%{search}%");
            qb.push(" AND (s.number ILIKE ")
                .push_bind(pat.clone())
                .push(" OR EXISTS (SELECT 1 FROM mise_pos_sale_lines sl WHERE sl.sale_id = s.id AND (sl.sku_snap ILIKE ")
                .push_bind(pat.clone())
                .push(" OR sl.product_name_snap ILIKE ")
                .push_bind(pat)
                .push(")))");
        }
    };

    let mut cqb = QueryBuilder::<Postgres>::new("SELECT COUNT(*) FROM mise_pos_sales s");
    push_f(&mut cqb);
    let total: i64 = cqb.build_query_scalar().fetch_one(&state.pool).await?;

    let mut qb = QueryBuilder::<Postgres>::new("SELECT s.id, s.branch_id FROM mise_pos_sales s");
    push_f(&mut qb);
    qb.push(" ORDER BY s.created_at DESC LIMIT ")
        .push_bind(page_size)
        .push(" OFFSET ")
        .push_bind(offset);
    let rows: Vec<(Uuid, Uuid)> = qb.build_query_as().fetch_all(&state.pool).await?;

    let mut cost_cache: HashMap<Uuid, bool> = HashMap::new();
    let mut results = Vec::with_capacity(rows.len());
    for (id, bid) in rows {
        let inc = if let Some(v) = cost_cache.get(&bid) {
            *v
        } else {
            let scope = assert_branch_access(&state.pool, &user, bid).await?;
            let v = can_view_cost(&state, user.id, &scope).await?;
            cost_cache.insert(bid, v);
            v
        };
        results.push(fetch_sale_dto(&state.pool, id, inc).await?);
    }
    Ok(Json(paginated_response(
        total,
        page,
        page_size,
        results,
        "/api/v1/pos/sales/",
    )))
}

pub async fn sales_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let sid = parse_uuid_param(&id, "id")?;
    let bid: Uuid = sqlx::query_scalar("SELECT branch_id FROM mise_pos_sales WHERE id=$1")
        .bind(sid)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| AppError::NotFound("POS sale not found.".into()))?;
    let scope = require_branch_perm(&state, &user, bid, "pos.sell").await?;
    let inc = can_view_cost(&state, user.id, &scope).await?;
    Ok(Json(fetch_sale_dto(&state.pool, sid, inc).await?))
}

pub async fn sales_by_key(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(key): Path<String>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let trimmed = key.trim();
    if trimmed.is_empty() {
        return Err(AppError::BadRequest("Idempotency key is required.".into()));
    }
    let accessible_orgs = mise_core::tenancy::get_accessible_org_ids(&state.pool, user.id).await?;
    let row: Option<(Uuid, Uuid)> = sqlx::query_as(
        "SELECT id, branch_id FROM mise_pos_sales
         WHERE organization_id = ANY($1)
           AND (idempotency_key=$2 OR complete_idempotency_key=$2) LIMIT 1",
    )
    .bind(&accessible_orgs)
    .bind(trimmed)
    .fetch_optional(&state.pool)
    .await?;
    let Some((sid, bid)) = row else {
        return Err(AppError::NotFound(
            "No sale found for this idempotency key.".into(),
        ));
    };
    let scope = require_branch_perm(&state, &user, bid, "pos.sell").await?;
    let inc = can_view_cost(&state, user.id, &scope).await?;
    Ok(Json(fetch_sale_dto(&state.pool, sid, inc).await?))
}

pub async fn sales_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let shift_id = parse_uuid_param(&opt_str(&body, "shift_id"), "shift_id")?;
    let (org_id, comp_id, branch_id, wh_id, reg_id, cur, sh_status): (
        Uuid,
        Uuid,
        Uuid,
        Uuid,
        Uuid,
        String,
        String,
    ) = sqlx::query_as(
        "SELECT organization_id, company_id, branch_id, warehouse_id, register_id, currency, status
         FROM mise_pos_shifts WHERE id=$1",
    )
    .bind(shift_id)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(|| AppError::NotFound("POS shift not found.".into()))?;
    let scope = require_branch_perm(&state, &user, branch_id, "pos.sell").await?;
    let inc_cost = can_view_cost(&state, user.id, &scope).await?;

    let lines = parse_and_merge_lines(&body)?;
    if lines.is_empty() {
        return Err(AppError::field_error(
            "lines",
            "Cart must contain at least one item.",
        ));
    }
    let idem = opt_str(&body, "idempotency_key");
    let notes = opt_str(&body, "notes");

    let mut tx = state.pool.begin().await?;
    if !idem.is_empty() {
        let existing: Option<(Uuid, Uuid)> = sqlx::query_as(
            "SELECT id, shift_id FROM mise_pos_sales WHERE organization_id=$1 AND idempotency_key=$2 LIMIT 1",
        )
        .bind(org_id)
        .bind(&idem)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some((eid, eshift)) = existing {
            let existing_lines: Vec<(Uuid, Decimal)> = sqlx::query_as(
                "SELECT variant_id, qty FROM mise_pos_sale_lines WHERE sale_id=$1 ORDER BY variant_id ASC",
            )
            .bind(eid)
            .fetch_all(&mut *tx)
            .await?;
            let matches = eshift == shift_id && existing_lines == lines;
            if !matches {
                return Err(AppError::Conflict(format!(
                    "Idempotency key '{idem}' was already used for a different POS sale."
                )));
            }
            tx.commit().await?;
            return Ok((
                StatusCode::OK,
                Json(fetch_sale_dto(&state.pool, eid, inc_cost).await?),
            ));
        }
    }

    if sh_status != "open" {
        return Err(AppError::Conflict(
            "Cannot create sale on a closed shift.".into(),
        ));
    }

    let main_loc_id = get_default_location_tx(&mut tx, wh_id, "main").await?;
    let loc = load_location_ctx_tx(&mut tx, main_loc_id).await?;
    let sale_id = Uuid::new_v4();
    let number = gen_doc_number("CHK");
    let now = Utc::now();

    let ins = sqlx::query(
        "INSERT INTO mise_pos_sales
         (id, created_at, updated_at, organization_id, company_id, branch_id, warehouse_id, register_id, shift_id,
          cashier_id, number, status, currency, subtotal, total_amount, paid_cash, paid_card, cash_tendered,
          cash_change, total_cost, is_simulated_payment, idempotency_key, notes)
         VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,$10,'draft',$11,0,0,0,0,0,0,0,true,$12,$13)",
    )
    .bind(sale_id)
    .bind(now)
    .bind(org_id)
    .bind(comp_id)
    .bind(branch_id)
    .bind(wh_id)
    .bind(reg_id)
    .bind(shift_id)
    .bind(user.id)
    .bind(&number)
    .bind(&cur)
    .bind(&idem)
    .bind(&notes)
    .execute(&mut *tx)
    .await;
    if let Err(e) = ins {
        if is_unique_violation(&e) && !idem.is_empty() {
            let _ = tx.rollback().await;
            let existing: Option<(Uuid, Uuid)> = sqlx::query_as(
                "SELECT id, shift_id FROM mise_pos_sales WHERE organization_id=$1 AND idempotency_key=$2 LIMIT 1",
            )
            .bind(org_id)
            .bind(&idem)
            .fetch_optional(&state.pool)
            .await?;
            if let Some((eid, eshift)) = existing {
                let existing_lines: Vec<(Uuid, Decimal)> = sqlx::query_as(
                    "SELECT variant_id, qty FROM mise_pos_sale_lines WHERE sale_id=$1 ORDER BY variant_id ASC",
                )
                .bind(eid)
                .fetch_all(&state.pool)
                .await?;
                if eshift != shift_id || existing_lines != lines {
                    return Err(AppError::Conflict(format!(
                        "Idempotency key '{idem}' was already used for a different POS sale."
                    )));
                }
                return Ok((
                    StatusCode::OK,
                    Json(fetch_sale_dto(&state.pool, eid, inc_cost).await?),
                ));
            }
            return Err(AppError::Conflict(format!(
                "Idempotency key '{idem}' conflict while creating POS sale."
            )));
        }
        return Err(e.into());
    }

    let subtotal =
        write_sale_lines_and_reserve_tx(&mut tx, sale_id, &number, &loc, user.id, &lines).await?;
    sqlx::query(
        "UPDATE mise_pos_sales SET subtotal=$1, total_amount=$1, updated_at=$2 WHERE id=$3",
    )
    .bind(subtotal)
    .bind(now)
    .bind(sale_id)
    .execute(&mut *tx)
    .await?;

    record_audit_event_tx(
        &mut tx,
        "pos.sale_created",
        "pos_sale",
        &sale_id.to_string(),
        Some(user.id),
        &user.email,
        Some(scope.organization_id),
        Some(scope.company_id),
        Some(scope.id),
        json!({ "number": number, "shift_id": shift_id, "total_amount": fmt2(subtotal) }),
    )
    .await?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(fetch_sale_dto(&state.pool, sale_id, inc_cost).await?),
    ))
}

pub async fn sales_lines_patch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let sale_id = parse_uuid_param(&id, "id")?;
    let (bid, wh_id): (Uuid, Uuid) =
        sqlx::query_as("SELECT branch_id, warehouse_id FROM mise_pos_sales WHERE id=$1")
            .bind(sale_id)
            .fetch_optional(&state.pool)
            .await?
            .ok_or_else(|| AppError::NotFound("POS sale not found.".into()))?;
    let scope = require_branch_perm(&state, &user, bid, "pos.sell").await?;
    let inc_cost = can_view_cost(&state, user.id, &scope).await?;
    let lines = parse_and_merge_lines(&body)?;

    let mut tx = state.pool.begin().await?;
    let (status, number, shift_id): (String, String, Uuid) = sqlx::query_as(
        "SELECT status, number, shift_id FROM mise_pos_sales WHERE id=$1 FOR UPDATE",
    )
    .bind(sale_id)
    .fetch_one(&mut *tx)
    .await?;
    if status != "draft" {
        return Err(AppError::Conflict(
            "Cart lines can only be edited while sale is in draft status (cancel partially paid sales instead).".into(),
        ));
    }
    let sh_status: String =
        sqlx::query_scalar("SELECT status FROM mise_pos_shifts WHERE id=$1 FOR UPDATE")
            .bind(shift_id)
            .fetch_one(&mut *tx)
            .await?;
    if sh_status != "open" {
        return Err(AppError::Conflict(
            "Cannot edit draft sale on a closed shift.".into(),
        ));
    }

    release_sale_reservations_tx(&mut tx, sale_id, user.id).await?;
    sqlx::query("DELETE FROM mise_pos_sale_lines WHERE sale_id=$1")
        .bind(sale_id)
        .execute(&mut *tx)
        .await?;

    let main_loc_id = get_default_location_tx(&mut tx, wh_id, "main").await?;
    let loc = load_location_ctx_tx(&mut tx, main_loc_id).await?;
    let subtotal = if lines.is_empty() {
        ZERO
    } else {
        write_sale_lines_and_reserve_tx(&mut tx, sale_id, &number, &loc, user.id, &lines).await?
    };
    sqlx::query(
        "UPDATE mise_pos_sales SET subtotal=$1, total_amount=$1, updated_at=$2 WHERE id=$3",
    )
    .bind(subtotal)
    .bind(Utc::now())
    .bind(sale_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(fetch_sale_dto(&state.pool, sale_id, inc_cost).await?))
}

pub async fn sales_add_payment(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let sale_id = parse_uuid_param(&id, "id")?;
    let (org_id, comp_id, branch_id, shift_id): (Uuid, Uuid, Uuid, Uuid) = sqlx::query_as(
        "SELECT organization_id, company_id, branch_id, shift_id FROM mise_pos_sales WHERE id=$1",
    )
    .bind(sale_id)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(|| AppError::NotFound("POS sale not found.".into()))?;
    let scope = require_branch_perm(&state, &user, branch_id, "pos.sell").await?;
    let inc_cost = can_view_cost(&state, user.id, &scope).await?;

    let method = opt_str(&body, "method").to_ascii_lowercase();
    if method != "cash" && method != "card" {
        return Err(AppError::field_error(
            "method",
            "Payment method must be 'cash' or 'card'.",
        ));
    }
    let amount = parse_money_ge0(&body, "amount", false)?;
    if amount <= ZERO {
        return Err(AppError::field_error(
            "amount",
            "Payment amount must be greater than zero.",
        ));
    }
    let tendered = if body.get("tendered_amount").is_some() {
        parse_money_ge0(&body, "tendered_amount", false)?
    } else {
        amount
    };
    if tendered < amount {
        return Err(AppError::field_error(
            "tendered_amount",
            "Tendered amount cannot be less than applied payment amount.",
        ));
    }
    let idem = opt_str(&body, "idempotency_key");
    let auto_complete = body
        .get("auto_complete")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let mut tx = state.pool.begin().await?;
    if !idem.is_empty() {
        #[allow(clippy::type_complexity)]
        let existing: Option<(Option<Uuid>, String, Decimal, Decimal)> = sqlx::query_as(
            "SELECT sale_id, method, amount, tendered_amount FROM mise_pos_payments
             WHERE organization_id=$1 AND idempotency_key=$2 LIMIT 1",
        )
        .bind(org_id)
        .bind(&idem)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some((esale, emethod, eamt, etend)) = existing {
            if esale != Some(sale_id)
                || emethod != method
                || q2(eamt) != amount
                || q2(etend) != tendered
            {
                return Err(AppError::Conflict(format!(
                    "Idempotency key '{idem}' was already used for a different payment."
                )));
            }
            tx.commit().await?;
            return Ok((
                StatusCode::OK,
                Json(fetch_sale_dto(&state.pool, sale_id, inc_cost).await?),
            ));
        }
    }

    let (status, total_amount, paid_cash, paid_card, cash_tendered, cash_change, number): (
        String,
        Decimal,
        Decimal,
        Decimal,
        Decimal,
        Decimal,
        String,
    ) = sqlx::query_as(
        "SELECT status, total_amount, paid_cash, paid_card, cash_tendered, cash_change, number
         FROM mise_pos_sales WHERE id=$1 FOR UPDATE",
    )
    .bind(sale_id)
    .fetch_one(&mut *tx)
    .await?;

    if status != "draft" && status != "partially_paid" {
        return Err(AppError::Conflict(format!(
            "Cannot add payment to sale in status '{status}'."
        )));
    }
    let sh_status: String =
        sqlx::query_scalar("SELECT status FROM mise_pos_shifts WHERE id=$1 FOR UPDATE")
            .bind(shift_id)
            .fetch_one(&mut *tx)
            .await?;
    if sh_status != "open" {
        return Err(AppError::Conflict(
            "Cannot accept payment on a closed shift.".into(),
        ));
    }

    let balance_due = q2(total_amount - paid_cash - paid_card);
    if balance_due <= ZERO {
        return Err(AppError::Conflict("Sale is already fully paid.".into()));
    }
    if amount > balance_due {
        return Err(AppError::ConflictJson(json!({
            "code": "overpayment_not_allowed",
            "detail": format!("Payment {} exceeds remaining balance {}.", fmt2(amount), fmt2(balance_due)),
            "balance_due": fmt2(balance_due),
        })));
    }
    if method == "card" && tendered > amount {
        return Err(AppError::ConflictJson(json!({
            "code": "card_overpayment_not_allowed",
            "detail": "Card payment cannot exceed the applied amount (no cash change on card).",
        })));
    }

    let change = if method == "cash" {
        q2(tendered - amount)
    } else {
        ZERO
    };
    let now = Utc::now();
    let ins = sqlx::query(
        "INSERT INTO mise_pos_payments
         (id, created_at, organization_id, company_id, branch_id, shift_id, sale_id, refund_id,
          method, direction, amount, tendered_amount, change_amount, is_simulated, status, actor_id, idempotency_key)
         VALUES ($1,$2,$3,$4,$5,$6,$7,NULL,$8,'in',$9,$10,$11,true,'confirmed',$12,$13)",
    )
    .bind(Uuid::new_v4())
    .bind(now)
    .bind(org_id)
    .bind(comp_id)
    .bind(branch_id)
    .bind(shift_id)
    .bind(sale_id)
    .bind(&method)
    .bind(amount)
    .bind(tendered)
    .bind(change)
    .bind(user.id)
    .bind(&idem)
    .execute(&mut *tx)
    .await;
    if let Err(e) = ins {
        if is_unique_violation(&e) && !idem.is_empty() {
            let _ = tx.rollback().await;
            #[allow(clippy::type_complexity)]
            let existing: Option<(Option<Uuid>, String, Decimal, Decimal)> = sqlx::query_as(
                "SELECT sale_id, method, amount, tendered_amount FROM mise_pos_payments
                 WHERE organization_id=$1 AND idempotency_key=$2 LIMIT 1",
            )
            .bind(org_id)
            .bind(&idem)
            .fetch_optional(&state.pool)
            .await?;
            if let Some((esale, emethod, eamt, etend)) = existing {
                if esale != Some(sale_id)
                    || emethod != method
                    || q2(eamt) != amount
                    || q2(etend) != tendered
                {
                    return Err(AppError::Conflict(format!(
                        "Idempotency key '{idem}' was already used for a different payment."
                    )));
                }
                return Ok((
                    StatusCode::OK,
                    Json(fetch_sale_dto(&state.pool, sale_id, inc_cost).await?),
                ));
            }
            return Err(AppError::Conflict(format!(
                "Idempotency key '{idem}' conflict while recording payment."
            )));
        }
        return Err(e.into());
    }

    let new_cash = if method == "cash" {
        q2(paid_cash + amount)
    } else {
        paid_cash
    };
    let new_card = if method == "card" {
        q2(paid_card + amount)
    } else {
        paid_card
    };
    let new_tendered = if method == "cash" {
        q2(cash_tendered + tendered)
    } else {
        cash_tendered
    };
    let new_change = if method == "cash" {
        q2(cash_change + change)
    } else {
        cash_change
    };

    sqlx::query(
        "UPDATE mise_pos_sales
         SET status='partially_paid', paid_cash=$1, paid_card=$2, cash_tendered=$3, cash_change=$4, updated_at=$5
         WHERE id=$6",
    )
    .bind(new_cash)
    .bind(new_card)
    .bind(new_tendered)
    .bind(new_change)
    .bind(now)
    .bind(sale_id)
    .execute(&mut *tx)
    .await?;

    record_audit_event_tx(
        &mut tx,
        "pos.payment_recorded",
        "pos_sale",
        &sale_id.to_string(),
        Some(user.id),
        &user.email,
        Some(scope.organization_id),
        Some(scope.company_id),
        Some(scope.id),
        json!({
            "number": number,
            "method": method,
            "amount": fmt2(amount),
            "tendered_amount": fmt2(tendered),
            "change_amount": fmt2(change),
            "is_simulated": true,
        }),
    )
    .await?;

    if auto_complete && q2(new_cash + new_card) == q2(total_amount) {
        let comp_idem = if idem.is_empty() {
            String::new()
        } else {
            format!("{idem}:complete")
        };
        complete_sale_tx(&mut tx, sale_id, &user, &comp_idem).await?;
    }

    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(fetch_sale_dto(&state.pool, sale_id, inc_cost).await?),
    ))
}

pub async fn sales_complete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Option<Json<Value>>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let sale_id = parse_uuid_param(&id, "id")?;
    let bid: Uuid = sqlx::query_scalar("SELECT branch_id FROM mise_pos_sales WHERE id=$1")
        .bind(sale_id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| AppError::NotFound("POS sale not found.".into()))?;
    let scope = require_branch_perm(&state, &user, bid, "pos.sell").await?;
    let inc_cost = can_view_cost(&state, user.id, &scope).await?;
    let idem = body
        .map(|b| opt_str(&b.0, "idempotency_key"))
        .unwrap_or_default();

    let mut tx = state.pool.begin().await?;
    complete_sale_tx(&mut tx, sale_id, &user, &idem).await?;
    tx.commit().await?;
    Ok(Json(fetch_sale_dto(&state.pool, sale_id, inc_cost).await?))
}

pub async fn sales_cancel(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Option<Json<Value>>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let sale_id = parse_uuid_param(&id, "id")?;
    let bid: Uuid = sqlx::query_scalar("SELECT branch_id FROM mise_pos_sales WHERE id=$1")
        .bind(sale_id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| AppError::NotFound("POS sale not found.".into()))?;
    let scope = require_branch_perm(&state, &user, bid, "pos.sell").await?;
    let inc_cost = can_view_cost(&state, user.id, &scope).await?;
    let val = body.map(|b| b.0).unwrap_or_else(|| json!({}));
    let reason = opt_str(&val, "reason");
    let idem = opt_str(&val, "idempotency_key");

    let mut tx = state.pool.begin().await?;
    let (status, number, prev_idem, paid_cash, paid_card): (
        String,
        String,
        String,
        Decimal,
        Decimal,
    ) = sqlx::query_as(
        "SELECT status, number, cancel_idempotency_key, paid_cash, paid_card
             FROM mise_pos_sales WHERE id=$1 FOR UPDATE",
    )
    .bind(sale_id)
    .fetch_one(&mut *tx)
    .await?;
    if status == "cancelled" {
        if !idem.is_empty() && prev_idem == idem {
            tx.commit().await?;
            return Ok(Json(fetch_sale_dto(&state.pool, sale_id, inc_cost).await?));
        }
        return Err(AppError::Conflict("Sale is already cancelled.".into()));
    }
    if status == "completed" {
        return Err(AppError::Conflict(
            "Completed sales cannot be cancelled; create a refund instead.".into(),
        ));
    }

    release_sale_reservations_tx(&mut tx, sale_id, user.id).await?;
    let now = Utc::now();
    let reversed_count = sqlx::query(
        "UPDATE mise_pos_payments
         SET status='reversed', reversed_at=$1, reversed_by_id=$2
         WHERE sale_id=$3 AND status='confirmed' AND direction='in'",
    )
    .bind(now)
    .bind(user.id)
    .bind(sale_id)
    .execute(&mut *tx)
    .await?
    .rows_affected();

    let upd = sqlx::query(
        "UPDATE mise_pos_sales
         SET status='cancelled', cancelled_at=$1, cancelled_by_id=$2, cancel_reason=$3,
             cancel_idempotency_key=$4, updated_at=$1
         WHERE id=$5",
    )
    .bind(now)
    .bind(user.id)
    .bind(&reason)
    .bind(&idem)
    .bind(sale_id)
    .execute(&mut *tx)
    .await;
    if let Err(e) = upd {
        if is_unique_violation(&e) && !idem.is_empty() {
            let _ = tx.rollback().await;
            return Err(AppError::Conflict(format!(
                "Idempotency key '{idem}' was already used to cancel another sale."
            )));
        }
        return Err(e.into());
    }

    record_audit_event_tx(
        &mut tx,
        "pos.sale_cancelled",
        "pos_sale",
        &sale_id.to_string(),
        Some(user.id),
        &user.email,
        Some(scope.organization_id),
        Some(scope.company_id),
        Some(scope.id),
        json!({
            "number": number,
            "reason": reason,
            "reversed_payments_count": reversed_count,
            "reversed_cash": fmt2(paid_cash),
            "reversed_card": fmt2(paid_card),
        }),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(fetch_sale_dto(&state.pool, sale_id, inc_cost).await?))
}

// ---------- HTTP Handlers: Refunds ----------

pub async fn refunds_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<BranchQuery>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let branch_ids = scoped_branch_ids(&state, &user, "pos.refund", q.branch_id.as_deref()).await?;
    let page = q.page.unwrap_or(1).max(1);
    let page_size = q.page_size.unwrap_or(30).clamp(1, 100);
    let offset = (page - 1) * page_size;
    if branch_ids.is_empty() {
        return Ok(Json(paginated_response(
            0,
            page,
            page_size,
            vec![],
            "/api/v1/pos/refunds/",
        )));
    }

    let status_filter = q.status.as_deref().filter(|s| !s.is_empty());
    let mut cqb = QueryBuilder::<Postgres>::new(
        "SELECT COUNT(*) FROM mise_pos_refunds WHERE branch_id = ANY(",
    );
    cqb.push_bind(branch_ids.clone()).push(")");
    if let Some(st) = status_filter {
        cqb.push(" AND status = ").push_bind(st);
    }
    let total: i64 = cqb.build_query_scalar().fetch_one(&state.pool).await?;

    let mut qb = QueryBuilder::<Postgres>::new(
        "SELECT id, branch_id FROM mise_pos_refunds WHERE branch_id = ANY(",
    );
    qb.push_bind(branch_ids).push(")");
    if let Some(st) = status_filter {
        qb.push(" AND status = ").push_bind(st);
    }
    qb.push(" ORDER BY created_at DESC LIMIT ")
        .push_bind(page_size)
        .push(" OFFSET ")
        .push_bind(offset);
    let rows: Vec<(Uuid, Uuid)> = qb.build_query_as().fetch_all(&state.pool).await?;

    let mut cost_cache: HashMap<Uuid, bool> = HashMap::new();
    let mut results = Vec::with_capacity(rows.len());
    for (id, bid) in rows {
        let inc = if let Some(v) = cost_cache.get(&bid) {
            *v
        } else {
            let scope = assert_branch_access(&state.pool, &user, bid).await?;
            let v = can_view_cost(&state, user.id, &scope).await?;
            cost_cache.insert(bid, v);
            v
        };
        results.push(fetch_refund_dto(&state.pool, id, inc).await?);
    }
    Ok(Json(paginated_response(
        total,
        page,
        page_size,
        results,
        "/api/v1/pos/refunds/",
    )))
}

pub async fn refunds_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let rid = parse_uuid_param(&id, "id")?;
    let bid: Uuid = sqlx::query_scalar("SELECT branch_id FROM mise_pos_refunds WHERE id=$1")
        .bind(rid)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| AppError::NotFound("POS refund not found.".into()))?;
    let scope = require_branch_perm(&state, &user, bid, "pos.refund").await?;
    let inc = can_view_cost(&state, user.id, &scope).await?;
    Ok(Json(fetch_refund_dto(&state.pool, rid, inc).await?))
}

pub async fn sales_refund_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(sale_id_raw): Path<String>,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let sale_id = parse_uuid_param(&sale_id_raw, "id")?;
    let (org_id, comp_id, branch_id, wh_id, cur, sale_status): (
        Uuid,
        Uuid,
        Uuid,
        Uuid,
        String,
        String,
    ) = sqlx::query_as(
        "SELECT organization_id, company_id, branch_id, warehouse_id, currency, status
             FROM mise_pos_sales WHERE id=$1",
    )
    .bind(sale_id)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(|| AppError::NotFound("POS sale not found.".into()))?;
    let scope = require_branch_perm(&state, &user, branch_id, "pos.refund").await?;
    let inc_cost = can_view_cost(&state, user.id, &scope).await?;
    let can_approve = user_has_permission(
        &state.pool,
        user.id,
        "pos.refund.approve",
        Some(scope.organization_id),
        Some(scope.id),
    )
    .await?;

    if sale_status != "completed" {
        return Err(AppError::Conflict(
            "Only completed sales can be refunded.".into(),
        ));
    }
    let method = {
        let m = opt_str(&body, "refund_method").to_ascii_lowercase();
        if m.is_empty() {
            "cash".to_string()
        } else {
            m
        }
    };
    if method != "cash" && method != "card" {
        return Err(AppError::field_error(
            "refund_method",
            "Refund method must be 'cash' or 'card'.",
        ));
    }
    let reason = opt_str(&body, "reason");
    if reason.is_empty() {
        return Err(AppError::field_error(
            "reason",
            "Refund reason is required.",
        ));
    }
    let shift_id = if let Some(raw) = body
        .get("shift_id")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        parse_uuid_param(raw, "shift_id")?
    } else {
        sqlx::query_scalar(
            "SELECT id FROM mise_pos_shifts WHERE branch_id=$1 AND status='open' ORDER BY opened_at DESC LIMIT 1",
        )
        .bind(branch_id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| AppError::Conflict("Open a shift in this branch before processing a refund.".into()))?
    };

    let arr = body
        .get("lines")
        .and_then(|v| v.as_array())
        .ok_or_else(|| AppError::field_error("lines", "Expected an array of refund lines."))?;
    let mut merged: BTreeMap<Uuid, Decimal> = BTreeMap::new();
    for item in arr {
        let lid = parse_uuid_param(
            item.get("sale_line_id")
                .and_then(|v| v.as_str())
                .unwrap_or(""),
            "sale_line_id",
        )?;
        let qty = parse_qty_gt0(item.get("qty").unwrap_or(&json!("0")), "qty")?;
        merged
            .entry(lid)
            .and_modify(|q| *q = q4(*q + qty))
            .or_insert(qty);
    }
    if merged.is_empty() {
        return Err(AppError::field_error(
            "lines",
            "Select at least one line to refund.",
        ));
    }
    let idem = opt_str(&body, "idempotency_key");

    let mut tx = state.pool.begin().await?;
    if !idem.is_empty() {
        let existing: Option<(Uuid, Uuid, Uuid, String)> = sqlx::query_as(
            "SELECT id, original_sale_id, shift_id, refund_method FROM mise_pos_refunds
             WHERE organization_id=$1 AND idempotency_key=$2 LIMIT 1",
        )
        .bind(org_id)
        .bind(&idem)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some((eid, esale, eshift, emeth)) = existing {
            let ex_lines: Vec<(Uuid, Decimal)> = sqlx::query_as(
                "SELECT sale_line_id, qty FROM mise_pos_refund_lines WHERE refund_id=$1 ORDER BY sale_line_id ASC",
            )
            .bind(eid)
            .fetch_all(&mut *tx)
            .await?;
            let req_lines: Vec<(Uuid, Decimal)> = merged.iter().map(|(k, v)| (*k, *v)).collect();
            if esale != sale_id || eshift != shift_id || emeth != method || ex_lines != req_lines {
                return Err(AppError::Conflict(format!(
                    "Idempotency key '{idem}' was already used for a different refund."
                )));
            }
            tx.commit().await?;
            return Ok((
                StatusCode::OK,
                Json(fetch_refund_dto(&state.pool, eid, inc_cost).await?),
            ));
        }
    }

    let (sh_branch, sh_status): (Uuid, String) =
        sqlx::query_as("SELECT branch_id, status FROM mise_pos_shifts WHERE id=$1 FOR UPDATE")
            .bind(shift_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| AppError::NotFound("Shift not found.".into()))?;
    if sh_branch != branch_id {
        return Err(AppError::BadRequest(
            "Refund shift must belong to the sale's branch.".into(),
        ));
    }
    if sh_status != "open" {
        return Err(AppError::Conflict("Target shift is closed.".into()));
    }

    let refund_id = Uuid::new_v4();
    let number = gen_doc_number("REF");
    let now = Utc::now();
    let mut est_total = ZERO;

    let ins = sqlx::query(
        "INSERT INTO mise_pos_refunds
         (id, created_at, updated_at, organization_id, company_id, branch_id, warehouse_id, shift_id,
          original_sale_id, number, status, currency, refund_method, reason, requested_by_id,
          approved_by_id, total_amount, total_cost_restored, is_simulated_payment, idempotency_key)
         VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,'pending_approval',$10,$11,$12,$13,NULL,0,0,true,$14)",
    )
    .bind(refund_id)
    .bind(now)
    .bind(org_id)
    .bind(comp_id)
    .bind(branch_id)
    .bind(wh_id)
    .bind(shift_id)
    .bind(sale_id)
    .bind(&number)
    .bind(&cur)
    .bind(&method)
    .bind(&reason)
    .bind(user.id)
    .bind(&idem)
    .execute(&mut *tx)
    .await;
    if let Err(e) = ins {
        if is_unique_violation(&e) && !idem.is_empty() {
            let _ = tx.rollback().await;
            let existing: Option<(Uuid, Uuid, Uuid, String)> = sqlx::query_as(
                "SELECT id, original_sale_id, shift_id, refund_method FROM mise_pos_refunds
                 WHERE organization_id=$1 AND idempotency_key=$2 LIMIT 1",
            )
            .bind(org_id)
            .bind(&idem)
            .fetch_optional(&state.pool)
            .await?;
            if let Some((eid, esale, eshift, emeth)) = existing {
                let ex_lines: Vec<(Uuid, Decimal)> = sqlx::query_as(
                    "SELECT sale_line_id, qty FROM mise_pos_refund_lines WHERE refund_id=$1 ORDER BY sale_line_id ASC",
                )
                .bind(eid)
                .fetch_all(&state.pool)
                .await?;
                let req_lines: Vec<(Uuid, Decimal)> =
                    merged.iter().map(|(k, v)| (*k, *v)).collect();
                if esale != sale_id
                    || eshift != shift_id
                    || emeth != method
                    || ex_lines != req_lines
                {
                    return Err(AppError::Conflict(format!(
                        "Idempotency key '{idem}' was already used for a different refund."
                    )));
                }
                return Ok((
                    StatusCode::OK,
                    Json(fetch_refund_dto(&state.pool, eid, inc_cost).await?),
                ));
            }
            return Err(AppError::Conflict(format!(
                "Idempotency key '{idem}' conflict while creating refund."
            )));
        }
        return Err(e.into());
    }

    for (sale_line_id, req_qty) in &merged {
        #[allow(clippy::type_complexity)]
        let sl: Option<(Uuid, Uuid, String, String, Decimal, Decimal, Decimal, Decimal, Decimal)> =
            sqlx::query_as(
                "SELECT product_id, variant_id, sku_snap, product_name_snap, qty, unit_price, line_total, refunded_qty, refunded_amount
                 FROM mise_pos_sale_lines WHERE id=$1 AND sale_id=$2 FOR UPDATE",
            )
            .bind(sale_line_id)
            .bind(sale_id)
            .fetch_optional(&mut *tx)
            .await?;
        let Some((
            pid,
            vid,
            sku,
            pname,
            sold_qty,
            unit_price,
            line_total,
            already_qty,
            already_amt,
        )) = sl
        else {
            return Err(AppError::BadRequest(format!(
                "Sale line {sale_line_id} does not belong to this sale."
            )));
        };
        let remaining_qty = q4(sold_qty - already_qty);
        if *req_qty > remaining_qty {
            return Err(AppError::ConflictJson(json!({
                "code": "over_refund",
                "detail": format!("Cannot refund {} of {sku}; only {} remaining.", fmt4(*req_qty), fmt4(remaining_qty)),
                "sku": sku,
                "requested_qty": fmt4(*req_qty),
                "remaining_qty": fmt4(remaining_qty),
            })));
        }
        let line_amt = if *req_qty == remaining_qty {
            q2(line_total - already_amt)
        } else {
            let c = q2(*req_qty * unit_price);
            let rem_a = q2(line_total - already_amt);
            if c > rem_a {
                rem_a
            } else {
                c
            }
        };
        est_total = q2(est_total + line_amt);

        sqlx::query(
            "INSERT INTO mise_pos_refund_lines
             (id, created_at, refund_id, sale_line_id, product_id, variant_id, sku_snap,
              product_name_snap, qty, unit_price, line_amount, cost_restored, stock_movement_id)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,0,NULL)",
        )
        .bind(Uuid::new_v4())
        .bind(now)
        .bind(refund_id)
        .bind(sale_line_id)
        .bind(pid)
        .bind(vid)
        .bind(&sku)
        .bind(&pname)
        .bind(*req_qty)
        .bind(unit_price)
        .bind(line_amt)
        .execute(&mut *tx)
        .await?;
    }

    sqlx::query("UPDATE mise_pos_refunds SET total_amount=$1 WHERE id=$2")
        .bind(est_total)
        .bind(refund_id)
        .execute(&mut *tx)
        .await?;

    if can_approve {
        let app_idem = if idem.is_empty() {
            String::new()
        } else {
            format!("{idem}:approve")
        };
        finalize_refund_tx(&mut tx, refund_id, Some(shift_id), &user, &app_idem).await?;
    } else {
        record_audit_event_tx(
            &mut tx,
            "pos.refund_requested",
            "pos_refund",
            &refund_id.to_string(),
            Some(user.id),
            &user.email,
            Some(scope.organization_id),
            Some(scope.company_id),
            Some(scope.id),
            json!({
                "number": number,
                "original_sale_id": sale_id,
                "shift_id": shift_id,
                "refund_method": method,
                "total_amount": fmt2(est_total),
                "requested_by_id": user.id,
                "reason": reason,
            }),
        )
        .await?;
    }

    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(fetch_refund_dto(&state.pool, refund_id, inc_cost).await?),
    ))
}

pub async fn refunds_approve(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Option<Json<Value>>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let rid = parse_uuid_param(&id, "id")?;
    let bid: Uuid = sqlx::query_scalar("SELECT branch_id FROM mise_pos_refunds WHERE id=$1")
        .bind(rid)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| AppError::NotFound("POS refund not found.".into()))?;
    let scope = require_branch_perm(&state, &user, bid, "pos.refund.approve").await?;
    let inc_cost = can_view_cost(&state, user.id, &scope).await?;
    let val = body.map(|b| b.0).unwrap_or_else(|| json!({}));
    let target_shift = val
        .get("shift_id")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| parse_uuid_param(s, "shift_id"))
        .transpose()?;
    let idem = opt_str(&val, "idempotency_key");

    let mut tx = state.pool.begin().await?;
    finalize_refund_tx(&mut tx, rid, target_shift, &user, &idem).await?;
    tx.commit().await?;
    Ok(Json(fetch_refund_dto(&state.pool, rid, inc_cost).await?))
}

pub async fn refunds_reject(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Option<Json<Value>>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let rid = parse_uuid_param(&id, "id")?;
    let bid: Uuid = sqlx::query_scalar("SELECT branch_id FROM mise_pos_refunds WHERE id=$1")
        .bind(rid)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| AppError::NotFound("POS refund not found.".into()))?;
    let scope = require_branch_perm(&state, &user, bid, "pos.refund.approve").await?;
    let inc_cost = can_view_cost(&state, user.id, &scope).await?;
    let reason = body.map(|b| opt_str(&b.0, "reason")).unwrap_or_default();

    let mut tx = state.pool.begin().await?;
    let (status, number, req_by): (String, String, Uuid) = sqlx::query_as(
        "SELECT status, number, requested_by_id FROM mise_pos_refunds WHERE id=$1 FOR UPDATE",
    )
    .bind(rid)
    .fetch_one(&mut *tx)
    .await?;
    if status != "pending_approval" {
        return Err(AppError::Conflict(
            "Only pending refunds can be rejected.".into(),
        ));
    }
    let now = Utc::now();
    sqlx::query(
        "UPDATE mise_pos_refunds SET status='rejected', approved_by_id=$1, updated_at=$2 WHERE id=$3",
    )
    .bind(user.id)
    .bind(now)
    .bind(rid)
    .execute(&mut *tx)
    .await?;
    record_audit_event_tx(
        &mut tx,
        "pos.refund_rejected",
        "pos_refund",
        &rid.to_string(),
        Some(user.id),
        &user.email,
        Some(scope.organization_id),
        Some(scope.company_id),
        Some(scope.id),
        json!({ "number": number, "requested_by_id": req_by, "rejected_by_id": user.id, "reason": reason }),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(fetch_refund_dto(&state.pool, rid, inc_cost).await?))
}

// ---------- Analytics (shared by POS endpoint, dashboard_summary & finance_metrics) ----------

pub async fn fetch_branch_pos_analytics(
    pool: &PgPool,
    branch_id: Uuid,
    period: &str,
    include_profit: bool,
) -> AppResult<Value> {
    let (currency, timezone): (String, String) = sqlx::query_as(
        "SELECT c.currency, c.timezone
         FROM mise_branches b JOIN mise_companies c ON c.id = b.company_id WHERE b.id = $1",
    )
    .bind(branch_id)
    .fetch_one(pool)
    .await?;

    let normalized_period = match period {
        "today" | "week" | "month" | "all" => period,
        _ => "today",
    };

    // Period start computed natively in the branch company's IANA timezone via PostgreSQL.
    let period_start: Option<DateTime<Utc>> = match normalized_period {
        "today" => {
            sqlx::query_scalar("SELECT date_trunc('day', now() AT TIME ZONE $1) AT TIME ZONE $1")
                .bind(&timezone)
                .fetch_one(pool)
                .await?
        }
        "week" => sqlx::query_scalar(
            "SELECT (date_trunc('day', now() AT TIME ZONE $1) - interval '6 days') AT TIME ZONE $1",
        )
        .bind(&timezone)
        .fetch_one(pool)
        .await?,
        "month" => {
            sqlx::query_scalar("SELECT date_trunc('month', now() AT TIME ZONE $1) AT TIME ZONE $1")
                .bind(&timezone)
                .fetch_one(pool)
                .await?
        }
        _ => None,
    };

    let (sales_count, gross_sales, sales_cogs): (i64, Decimal, Decimal) = sqlx::query_as(
        "SELECT COUNT(*)::bigint,
                COALESCE(SUM(total_amount), 0)::numeric(18,4),
                COALESCE(SUM(total_cost), 0)::numeric(18,4)
         FROM mise_pos_sales
         WHERE branch_id = $1 AND status = 'completed'
           AND ($2::timestamptz IS NULL OR completed_at >= $2)",
    )
    .bind(branch_id)
    .bind(period_start)
    .fetch_one(pool)
    .await?;

    let (refunds_count, refunds_total, refunds_cogs): (i64, Decimal, Decimal) = sqlx::query_as(
        "SELECT COUNT(*)::bigint,
                COALESCE(SUM(total_amount), 0)::numeric(18,4),
                COALESCE(SUM(total_cost_restored), 0)::numeric(18,4)
         FROM mise_pos_refunds
         WHERE branch_id = $1 AND status = 'completed'
           AND ($2::timestamptz IS NULL OR completed_at >= $2)",
    )
    .bind(branch_id)
    .bind(period_start)
    .fetch_one(pool)
    .await?;

    let open_shifts_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM mise_pos_shifts WHERE branch_id = $1 AND status = 'open'",
    )
    .bind(branch_id)
    .fetch_one(pool)
    .await?;

    let pending_refunds_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM mise_pos_refunds WHERE branch_id = $1 AND status = 'pending_approval'",
    )
    .bind(branch_id)
    .fetch_one(pool)
    .await?;

    let cash_discrepancies_total: Decimal = sqlx::query_scalar(
        "SELECT COALESCE(SUM(cash_discrepancy), 0)::numeric(18,4)
         FROM mise_pos_shifts
         WHERE branch_id = $1 AND status = 'closed'
           AND ($2::timestamptz IS NULL OR closed_at >= $2)",
    )
    .bind(branch_id)
    .bind(period_start)
    .fetch_one(pool)
    .await?;

    let net_sales = q2(gross_sales - refunds_total);
    let net_cogs = q2(sales_cogs - refunds_cogs);
    let gross_profit = q2(net_sales - net_cogs);
    let gross_margin_pct = if net_sales > ZERO {
        Some(fmt2(q2((gross_profit / net_sales) * Decimal::from(100))))
    } else {
        None
    };

    #[derive(sqlx::FromRow)]
    struct ShiftMini {
        id: Uuid,
        number: String,
        register_name: String,
        status: String,
        opened_by_name: String,
        expected_cash: Option<Decimal>,
        counted_cash: Option<Decimal>,
        cash_discrepancy: Option<Decimal>,
        opened_at: DateTime<Utc>,
        closed_at: Option<DateTime<Utc>>,
    }
    let shift_rows: Vec<ShiftMini> = sqlx::query_as(
        "SELECT s.id, s.number, reg.name AS register_name, s.status, u.full_name AS opened_by_name,
                s.expected_cash, s.counted_cash, s.cash_discrepancy, s.opened_at, s.closed_at
         FROM mise_pos_shifts s
         JOIN mise_pos_registers reg ON reg.id = s.register_id
         JOIN mise_users u ON u.id = s.opened_by_id
         WHERE s.branch_id = $1
         ORDER BY (CASE WHEN s.status='open' THEN 0 ELSE 1 END), s.opened_at DESC
         LIMIT 6",
    )
    .bind(branch_id)
    .fetch_all(pool)
    .await?;

    let shifts: Vec<Value> = shift_rows
        .into_iter()
        .map(|s| {
            json!({
                "id": s.id,
                "number": s.number,
                "register_name": s.register_name,
                "status": s.status,
                "opened_by_name": s.opened_by_name,
                "expected_cash": s.expected_cash.map(fmt2),
                "counted_cash": s.counted_cash.map(fmt2),
                "cash_discrepancy": s.cash_discrepancy.map(fmt2),
                "opened_at": s.opened_at.to_rfc3339(),
                "closed_at": s.closed_at.map(|d| d.to_rfc3339()),
            })
        })
        .collect();

    let mut out = json!({
        "branch_id": branch_id,
        "currency": currency,
        "timezone": timezone,
        "period": normalized_period,
        "period_start": period_start.map(|d| d.to_rfc3339()),
        "updated_at": Utc::now().to_rfc3339(),
        "sales_data_available": true,
        "sales_count": sales_count,
        "gross_sales": fmt2(gross_sales),
        "refunds_count": refunds_count,
        "refunds_total": fmt2(refunds_total),
        "net_sales": fmt2(net_sales),
        "open_shifts_count": open_shifts_count,
        "pending_refunds_count": pending_refunds_count,
        "cash_discrepancies_total": fmt2(cash_discrepancies_total),
        "shifts": shifts,
    });
    if include_profit {
        out["cost_basis"] = json!(fmt2(net_cogs));
        out["gross_profit"] = json!(fmt2(gross_profit));
        out["gross_margin_percent"] = json!(gross_margin_pct);
        out["net_profit"] = Value::Null;
    }
    Ok(out)
}

#[derive(Debug, Deserialize)]
pub struct AnalyticsQuery {
    pub branch_id: Option<String>,
    pub period: Option<String>,
}

pub async fn analytics(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<AnalyticsQuery>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let branch_id = if let Some(raw) = q.branch_id.as_deref().filter(|s| !s.is_empty()) {
        parse_uuid_param(raw, "branch_id")?
    } else {
        let ids = get_accessible_branch_ids(&state.pool, user.id, None, None).await?;
        *ids.first()
            .ok_or_else(|| AppError::Forbidden("No accessible branch.".into()))?
    };
    let scope = require_branch_perm(&state, &user, branch_id, "finance.view_reports").await?;
    let inc_profit = user_has_permission(
        &state.pool,
        user.id,
        "finance.view_profit",
        Some(scope.organization_id),
        Some(scope.id),
    )
    .await?
        && can_view_cost(&state, user.id, &scope).await?;
    let period = q.period.as_deref().unwrap_or("today");
    Ok(Json(
        fetch_branch_pos_analytics(&state.pool, branch_id, period, inc_profit).await?,
    ))
}
