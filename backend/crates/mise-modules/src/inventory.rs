use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use chrono::{DateTime, NaiveDate, Utc};
use mise_core::audit::{record_audit_event, record_audit_event_tx};
use mise_core::auth::AuthUser;
use mise_core::decimal::{fmt4, parse_decimal_field, q4, ZERO};
use mise_core::rbac::user_has_permission;
use mise_core::tenancy::{
    assert_branch_access, assert_warehouse_access, get_accessible_branch_ids, parse_uuid_param,
};
use mise_core::{AppError, AppResult};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{Postgres, QueryBuilder, Transaction};
use uuid::Uuid;

use crate::catalog::paginated_response;
use crate::state::AppState;

const DEFAULT_LOCATIONS: &[(&str, &str, &str, bool, bool)] = &[
    ("MAIN", "Основной", "main", true, true),
    ("QUARANTINE", "Карантин", "quarantine", false, false),
    ("DAMAGED", "Брак", "damaged", false, false),
    ("IN_TRANSIT", "В пути", "in_transit", false, false),
];

pub fn gen_doc_number(prefix: &str) -> String {
    let day = Utc::now().format("%Y%m%d");
    let suffix = &Uuid::new_v4().simple().to_string()[..5].to_ascii_uppercase();
    format!("{prefix}-{day}-{suffix}")
}

fn gen_batch_number(prefix: &str) -> String {
    let day = Utc::now().format("%Y%m%d");
    let suffix = &Uuid::new_v4().simple().to_string()[..6].to_ascii_uppercase();
    format!("{prefix}-{day}-{suffix}")
}

fn strip_keys(obj: &mut Value, keys: &[&str]) {
    if let Value::Object(map) = obj {
        for k in keys {
            map.remove(*k);
        }
    }
}

pub async fn ensure_warehouse_locations_tx(
    tx: &mut Transaction<'_, Postgres>,
    warehouse_id: Uuid,
) -> AppResult<()> {
    let wh: (Uuid, Uuid, Uuid) = sqlx::query_as(
        "SELECT organization_id, company_id, branch_id FROM mise_warehouses WHERE id=$1",
    )
    .bind(warehouse_id)
    .fetch_one(&mut **tx)
    .await?;
    let now = Utc::now();
    for (code, name, loc_type, sellable, is_default) in DEFAULT_LOCATIONS {
        sqlx::query(
            "INSERT INTO mise_stock_locations
             (id, created_at, updated_at, organization_id, company_id, branch_id, warehouse_id, code, name, location_type, is_sellable, is_default, is_active)
             VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,true)
             ON CONFLICT (warehouse_id, code) DO NOTHING",
        )
        .bind(Uuid::new_v4()).bind(now).bind(wh.0).bind(wh.1).bind(wh.2).bind(warehouse_id)
        .bind(*code).bind(*name).bind(*loc_type).bind(*sellable).bind(*is_default)
        .execute(&mut **tx).await?;
    }
    Ok(())
}

pub async fn get_default_location_tx(
    tx: &mut Transaction<'_, Postgres>,
    warehouse_id: Uuid,
    location_type: &str,
) -> AppResult<Uuid> {
    if let Some(id) = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM mise_stock_locations
         WHERE warehouse_id=$1 AND location_type=$2 AND is_active=true
         ORDER BY is_default DESC, code ASC LIMIT 1",
    )
    .bind(warehouse_id)
    .bind(location_type)
    .fetch_optional(&mut **tx)
    .await?
    {
        return Ok(id);
    }
    ensure_warehouse_locations_tx(tx, warehouse_id).await?;
    if let Some(id) = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM mise_stock_locations
         WHERE warehouse_id=$1 AND location_type=$2 AND is_active=true
         ORDER BY is_default DESC, code ASC LIMIT 1",
    )
    .bind(warehouse_id)
    .bind(location_type)
    .fetch_optional(&mut **tx)
    .await?
    {
        return Ok(id);
    }
    sqlx::query_scalar(
        "SELECT id FROM mise_stock_locations WHERE warehouse_id=$1 AND is_active=true LIMIT 1",
    )
    .bind(warehouse_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(Into::into)
}

#[derive(Debug, Clone)]
pub struct LocationCtx {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub company_id: Uuid,
    pub branch_id: Uuid,
    pub warehouse_id: Uuid,
    pub location_type: String,
}

pub async fn load_location_ctx_tx(
    tx: &mut Transaction<'_, Postgres>,
    location_id: Uuid,
) -> AppResult<LocationCtx> {
    let r: (Uuid, Uuid, Uuid, Uuid, Uuid, String) = sqlx::query_as(
        "SELECT id, organization_id, company_id, branch_id, warehouse_id, location_type
         FROM mise_stock_locations WHERE id=$1",
    )
    .bind(location_id)
    .fetch_one(&mut **tx)
    .await?;
    Ok(LocationCtx {
        id: r.0,
        organization_id: r.1,
        company_id: r.2,
        branch_id: r.3,
        warehouse_id: r.4,
        location_type: r.5,
    })
}

async fn validate_variant_tx(
    tx: &mut Transaction<'_, Postgres>,
    variant_id: Uuid,
    expected_company: Uuid,
) -> AppResult<(Uuid, Uuid, String, Decimal)> {
    let r: Option<(Uuid, Uuid, String, String, bool, Decimal)> = sqlx::query_as(
        "SELECT v.product_id, v.company_id, v.sku, p.product_type, p.track_inventory, COALESCE(v.purchase_price, p.purchase_price)
         FROM mise_product_variants v
         JOIN mise_products p ON p.id = v.product_id
         WHERE v.id = $1",
    )
    .bind(variant_id)
    .fetch_optional(&mut **tx)
    .await?;
    let Some((prod_id, comp_id, sku, ptype, track_inv, eff_cost)) = r else {
        return Err(AppError::NotFound("Product variant not found.".into()));
    };
    if comp_id != expected_company {
        return Err(AppError::BadRequest(
            "Location and product must belong to the same company.".into(),
        ));
    }
    if !track_inv {
        return Err(AppError::BadRequest(format!(
            "Product {sku} ({ptype}) does not track inventory."
        )));
    }
    Ok((prod_id, comp_id, sku, eff_cost))
}

#[derive(Debug)]
struct BalanceRow {
    id: Uuid,
    on_hand_qty: Decimal,
    reserved_qty: Decimal,
    total_value: Decimal,
    avg_unit_cost: Decimal,
    movement_version: i64,
}

async fn lock_or_create_balance_tx(
    tx: &mut Transaction<'_, Postgres>,
    loc: &LocationCtx,
    product_id: Uuid,
    variant_id: Uuid,
) -> AppResult<BalanceRow> {
    if let Some(r) = sqlx::query_as::<_, (Uuid, Decimal, Decimal, Decimal, Decimal, i64)>(
        "SELECT id, on_hand_qty, reserved_qty, total_value, avg_unit_cost, movement_version
         FROM mise_stock_balances WHERE location_id=$1 AND variant_id=$2 FOR UPDATE",
    )
    .bind(loc.id)
    .bind(variant_id)
    .fetch_optional(&mut **tx)
    .await?
    {
        return Ok(BalanceRow {
            id: r.0,
            on_hand_qty: r.1,
            reserved_qty: r.2,
            total_value: r.3,
            avg_unit_cost: r.4,
            movement_version: r.5,
        });
    }
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO mise_stock_balances
         (id, created_at, updated_at, organization_id, company_id, branch_id, warehouse_id, location_id, product_id, variant_id,
          on_hand_qty, reserved_qty, total_value, avg_unit_cost, movement_version)
         VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,0,0,0,0,0)
         ON CONFLICT (location_id, variant_id) DO NOTHING",
    )
    .bind(Uuid::new_v4()).bind(now).bind(loc.organization_id).bind(loc.company_id).bind(loc.branch_id)
    .bind(loc.warehouse_id).bind(loc.id).bind(product_id).bind(variant_id)
    .execute(&mut **tx).await?;

    let r: (Uuid, Decimal, Decimal, Decimal, Decimal, i64) = sqlx::query_as(
        "SELECT id, on_hand_qty, reserved_qty, total_value, avg_unit_cost, movement_version
         FROM mise_stock_balances WHERE location_id=$1 AND variant_id=$2 FOR UPDATE",
    )
    .bind(loc.id)
    .bind(variant_id)
    .fetch_one(&mut **tx)
    .await?;
    Ok(BalanceRow {
        id: r.0,
        on_hand_qty: r.1,
        reserved_qty: r.2,
        total_value: r.3,
        avg_unit_cost: r.4,
        movement_version: r.5,
    })
}

fn calc_avg(on_hand: Decimal, total_val: Decimal) -> (Decimal, Decimal) {
    if on_hand > ZERO {
        (total_val, q4(total_val / on_hand))
    } else {
        (ZERO, ZERO)
    }
}

#[derive(Debug, Clone)]
pub struct FifoSlice {
    pub batch_id: Uuid,
    pub batch_number: String,
    pub expiry_date: Option<NaiveDate>,
    pub received_at: DateTime<Utc>,
    pub supplier_id: Option<Uuid>,
    pub qty: Decimal,
    pub unit_cost: Decimal,
    pub total_cost: Decimal,
}

#[allow(clippy::too_many_arguments)]
pub async fn receive_stock_tx(
    tx: &mut Transaction<'_, Postgres>,
    loc: &LocationCtx,
    product_id: Uuid,
    variant_id: Uuid,
    qty: Decimal,
    unit_cost: Decimal,
    movement_type: &str,
    batch_number: &str,
    expiry_date: Option<NaiveDate>,
    received_at: Option<DateTime<Utc>>,
    supplier_id: Option<Uuid>,
    reference_type: &str,
    reference_id: &str,
    reference_code: &str,
    idempotency_key: &str,
    notes: &str,
    actor_id: Option<Uuid>,
) -> AppResult<(Uuid, Uuid, Decimal, Decimal)> {
    receive_stock_with_source_tx(
        tx,
        loc,
        product_id,
        variant_id,
        qty,
        unit_cost,
        movement_type,
        batch_number,
        expiry_date,
        received_at,
        supplier_id,
        reference_type,
        reference_id,
        "",
        reference_code,
        idempotency_key,
        notes,
        actor_id,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn receive_stock_with_source_tx(
    tx: &mut Transaction<'_, Postgres>,
    loc: &LocationCtx,
    product_id: Uuid,
    variant_id: Uuid,
    qty: Decimal,
    unit_cost: Decimal,
    movement_type: &str,
    batch_number: &str,
    expiry_date: Option<NaiveDate>,
    received_at: Option<DateTime<Utc>>,
    supplier_id: Option<Uuid>,
    reference_type: &str,
    reference_id: &str,
    source_line_id: &str,
    reference_code: &str,
    idempotency_key: &str,
    notes: &str,
    actor_id: Option<Uuid>,
) -> AppResult<(Uuid, Uuid, Decimal, Decimal)> {
    let qty_d = q4(qty);
    let cost_d = q4(unit_cost);
    if qty_d <= ZERO {
        return Err(AppError::BadRequest(
            "Receipt quantity must be greater than zero.".into(),
        ));
    }
    if cost_d < ZERO {
        return Err(AppError::BadRequest("Unit cost cannot be negative.".into()));
    }

    if !idempotency_key.is_empty() {
        #[allow(clippy::type_complexity)]
        let existing: Option<(Uuid, String, String, Uuid, Uuid, Uuid, Decimal, Decimal, Decimal)> = sqlx::query_as(
            "SELECT id, direction, movement_type, location_id, product_id, variant_id, qty, unit_cost, total_cost
             FROM mise_stock_movements WHERE organization_id=$1 AND idempotency_key=$2 LIMIT 1",
        )
        .bind(loc.organization_id)
        .bind(idempotency_key)
        .fetch_optional(&mut **tx)
        .await?;
        if let Some((mid, dir, mt, e_loc, e_prod, e_var, e_qty, e_uc, e_tc)) = existing {
            if dir != "in"
                || mt != movement_type
                || e_loc != loc.id
                || e_prod != product_id
                || e_var != variant_id
                || e_qty != qty_d
                || e_uc != cost_d
            {
                return Err(AppError::Conflict(format!(
                    "Idempotency key '{idempotency_key}' was already used for a different receipt operation."
                )));
            }
            let bid: Uuid = sqlx::query_scalar(
                "SELECT batch_id FROM mise_stock_movement_allocations WHERE movement_id=$1 LIMIT 1",
            )
            .bind(mid)
            .fetch_optional(&mut **tx)
            .await?
            .unwrap_or(Uuid::nil());
            return Ok((mid, bid, e_uc, e_tc));
        }
    }

    let now = received_at.unwrap_or_else(Utc::now);
    let total_cost = q4(qty_d * cost_d);
    let quarantined = loc.location_type == "quarantine";
    let damaged = loc.location_type == "damaged";

    let mut bal = lock_or_create_balance_tx(tx, loc, product_id, variant_id).await?;
    let batch_id = Uuid::new_v4();
    let mov_id = Uuid::new_v4();
    let lot = if batch_number.trim().is_empty() {
        gen_batch_number("LOT")
    } else {
        batch_number.to_string()
    };
    let batch_idem = if idempotency_key.is_empty() {
        String::new()
    } else {
        format!("{idempotency_key}:batch")
    };

    sqlx::query(
        "INSERT INTO mise_stock_batches
         (id, created_at, updated_at, organization_id, company_id, branch_id, warehouse_id, location_id, product_id, variant_id,
          batch_number, received_at, expiry_date, unit_cost, initial_qty, remaining_qty, supplier_id,
          source_doc_type, source_doc_id, source_line_id, is_quarantined, is_damaged, idempotency_key)
         VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$14,$15,$16,$17,$18,$19,$20,$21)",
    )
    .bind(batch_id).bind(Utc::now()).bind(loc.organization_id).bind(loc.company_id).bind(loc.branch_id)
    .bind(loc.warehouse_id).bind(loc.id).bind(product_id).bind(variant_id)
    .bind(&lot).bind(now).bind(expiry_date).bind(cost_d).bind(qty_d).bind(supplier_id)
    .bind(reference_type).bind(reference_id).bind(source_line_id).bind(quarantined).bind(damaged).bind(&batch_idem)
    .execute(&mut **tx).await?;

    sqlx::query(
        "INSERT INTO mise_stock_movements
         (id, created_at, updated_at, organization_id, company_id, branch_id, warehouse_id, location_id, product_id, variant_id,
          movement_type, direction, qty, unit_cost, total_cost, reference_type, reference_id, reference_code,
          reversal_of_id, idempotency_key, notes, posted_at, created_by_id)
         VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,$10,'in',$11,$12,$13,$14,$15,$16,NULL,$17,$18,$19,$20)",
    )
    .bind(mov_id).bind(Utc::now()).bind(loc.organization_id).bind(loc.company_id).bind(loc.branch_id)
    .bind(loc.warehouse_id).bind(loc.id).bind(product_id).bind(variant_id)
    .bind(movement_type).bind(qty_d).bind(cost_d).bind(total_cost)
    .bind(reference_type).bind(reference_id).bind(reference_code).bind(idempotency_key).bind(notes)
    .bind(now).bind(actor_id)
    .execute(&mut **tx).await?;

    sqlx::query(
        "INSERT INTO mise_stock_movement_allocations (id, created_at, updated_at, movement_id, batch_id, qty, unit_cost, total_cost)
         VALUES ($1,$2,$2,$3,$4,$5,$6,$7)",
    )
    .bind(Uuid::new_v4()).bind(Utc::now()).bind(mov_id).bind(batch_id).bind(qty_d).bind(cost_d).bind(total_cost)
    .execute(&mut **tx).await?;

    bal.on_hand_qty = q4(bal.on_hand_qty + qty_d);
    let (new_val, new_avg) = calc_avg(bal.on_hand_qty, q4(bal.total_value + total_cost));
    bal.total_value = new_val;
    bal.avg_unit_cost = new_avg;
    sqlx::query("UPDATE mise_stock_balances SET on_hand_qty=$1, total_value=$2, avg_unit_cost=$3, movement_version=movement_version+1, updated_at=$4 WHERE id=$5")
        .bind(bal.on_hand_qty).bind(bal.total_value).bind(bal.avg_unit_cost).bind(Utc::now()).bind(bal.id)
        .execute(&mut **tx).await?;

    Ok((mov_id, batch_id, cost_d, total_cost))
}

#[allow(clippy::too_many_arguments)]
pub async fn issue_stock_fifo_tx(
    tx: &mut Transaction<'_, Postgres>,
    loc: &LocationCtx,
    product_id: Uuid,
    variant_id: Uuid,
    sku: &str,
    qty: Decimal,
    movement_type: &str,
    reference_type: &str,
    reference_id: &str,
    reference_code: &str,
    idempotency_key: &str,
    from_reserved: bool,
    allow_non_sellable: bool,
    posted_at: Option<DateTime<Utc>>,
    notes: &str,
    actor_id: Option<Uuid>,
) -> AppResult<(Uuid, Decimal, Decimal, Vec<FifoSlice>)> {
    let qty_d = q4(qty);
    if qty_d <= ZERO {
        return Err(AppError::BadRequest(
            "Issue quantity must be greater than zero.".into(),
        ));
    }

    if !idempotency_key.is_empty() {
        #[allow(clippy::type_complexity)]
        let existing: Option<(Uuid, String, String, Uuid, Uuid, Uuid, Decimal, Decimal, Decimal)> = sqlx::query_as(
            "SELECT id, direction, movement_type, location_id, product_id, variant_id, qty, unit_cost, total_cost
             FROM mise_stock_movements WHERE organization_id=$1 AND idempotency_key=$2 LIMIT 1",
        )
        .bind(loc.organization_id).bind(idempotency_key).fetch_optional(&mut **tx).await?;
        if let Some((mid, dir, mt, e_loc, e_prod, e_var, e_qty, e_uc, e_tc)) = existing {
            if dir != "out"
                || mt != movement_type
                || e_loc != loc.id
                || e_prod != product_id
                || e_var != variant_id
                || e_qty != qty_d
            {
                return Err(AppError::Conflict(format!(
                    "Idempotency key '{idempotency_key}' was already used for a different issue operation."
                )));
            }
            type AllocRow = (
                Uuid,
                String,
                Option<NaiveDate>,
                DateTime<Utc>,
                Option<Uuid>,
                Decimal,
                Decimal,
                Decimal,
            );
            let allocs: Vec<AllocRow> = sqlx::query_as(
                "SELECT a.batch_id, b.batch_number, b.expiry_date, b.received_at, b.supplier_id, a.qty, a.unit_cost, a.total_cost
                 FROM mise_stock_movement_allocations a JOIN mise_stock_batches b ON b.id = a.batch_id
                 WHERE a.movement_id=$1 ORDER BY b.received_at, b.created_at, b.id",
            ).bind(mid).fetch_all(&mut **tx).await?;
            let slices = allocs
                .into_iter()
                .map(|a| FifoSlice {
                    batch_id: a.0,
                    batch_number: a.1,
                    expiry_date: a.2,
                    received_at: a.3,
                    supplier_id: a.4,
                    qty: a.5,
                    unit_cost: a.6,
                    total_cost: a.7,
                })
                .collect();
            return Ok((mid, e_uc, e_tc, slices));
        }
    }

    let mut bal = lock_or_create_balance_tx(tx, loc, product_id, variant_id).await?;
    let max_allowed = if from_reserved {
        bal.on_hand_qty
    } else {
        q4(bal.on_hand_qty - bal.reserved_qty)
    };
    if max_allowed < qty_d {
        return Err(AppError::Conflict(format!(
            "Insufficient stock for {sku}. Requested={qty_d}, allowed={max_allowed}."
        )));
    }

    let filter_sellable = !allow_non_sellable && loc.location_type == "main";
    #[allow(clippy::type_complexity)]
    let batches: Vec<(
        Uuid,
        String,
        Option<NaiveDate>,
        DateTime<Utc>,
        Option<Uuid>,
        Decimal,
        Decimal,
    )> = sqlx::query_as(
        "SELECT id, batch_number, expiry_date, received_at, supplier_id, remaining_qty, unit_cost
         FROM mise_stock_batches
         WHERE location_id=$1 AND variant_id=$2 AND remaining_qty > 0
           AND ($3 = false OR (is_quarantined = false AND is_damaged = false))
         ORDER BY received_at ASC, created_at ASC, id ASC
         FOR UPDATE",
    )
    .bind(loc.id)
    .bind(variant_id)
    .bind(filter_sellable)
    .fetch_all(&mut **tx)
    .await?;

    let mut remaining_to_issue = qty_d;
    let mut slices = Vec::new();
    let mut total_cost = ZERO;
    let now_upd = Utc::now();

    for (bid, bnum, exp, rec_at, sup_id, rem_qty, ucost) in batches {
        if remaining_to_issue <= ZERO {
            break;
        }
        let take = if rem_qty < remaining_to_issue {
            rem_qty
        } else {
            remaining_to_issue
        };
        let slice_cost = q4(take * ucost);
        let new_rem = q4(rem_qty - take);
        sqlx::query("UPDATE mise_stock_batches SET remaining_qty=$1, updated_at=$2 WHERE id=$3")
            .bind(new_rem)
            .bind(now_upd)
            .bind(bid)
            .execute(&mut **tx)
            .await?;
        slices.push(FifoSlice {
            batch_id: bid,
            batch_number: bnum,
            expiry_date: exp,
            received_at: rec_at,
            supplier_id: sup_id,
            qty: take,
            unit_cost: ucost,
            total_cost: slice_cost,
        });
        total_cost = q4(total_cost + slice_cost);
        remaining_to_issue = q4(remaining_to_issue - take);
    }

    if remaining_to_issue > ZERO {
        return Err(AppError::Conflict(format!(
            "Insufficient eligible FIFO batches for {sku}. Shortfall={remaining_to_issue}."
        )));
    }

    let unit_cost = q4(total_cost / qty_d);
    let now = posted_at.unwrap_or_else(Utc::now);
    let mov_id = Uuid::new_v4();

    sqlx::query(
        "INSERT INTO mise_stock_movements
         (id, created_at, updated_at, organization_id, company_id, branch_id, warehouse_id, location_id, product_id, variant_id,
          movement_type, direction, qty, unit_cost, total_cost, reference_type, reference_id, reference_code,
          reversal_of_id, idempotency_key, notes, posted_at, created_by_id)
         VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,$10,'out',$11,$12,$13,$14,$15,$16,NULL,$17,$18,$19,$20)",
    )
    .bind(mov_id).bind(now_upd).bind(loc.organization_id).bind(loc.company_id).bind(loc.branch_id)
    .bind(loc.warehouse_id).bind(loc.id).bind(product_id).bind(variant_id)
    .bind(movement_type).bind(qty_d).bind(unit_cost).bind(total_cost)
    .bind(reference_type).bind(reference_id).bind(reference_code).bind(idempotency_key).bind(notes)
    .bind(now).bind(actor_id)
    .execute(&mut **tx).await?;

    for s in &slices {
        sqlx::query(
            "INSERT INTO mise_stock_movement_allocations (id, created_at, updated_at, movement_id, batch_id, qty, unit_cost, total_cost)
             VALUES ($1,$2,$2,$3,$4,$5,$6,$7)",
        ).bind(Uuid::new_v4()).bind(now_upd).bind(mov_id).bind(s.batch_id).bind(s.qty).bind(s.unit_cost).bind(s.total_cost)
         .execute(&mut **tx).await?;
    }

    bal.on_hand_qty = q4(bal.on_hand_qty - qty_d);
    if from_reserved {
        let nr = q4(bal.reserved_qty - qty_d);
        bal.reserved_qty = if nr > ZERO { nr } else { ZERO };
    }
    let raw_val = q4(bal.total_value - total_cost);
    let (new_val, new_avg) = calc_avg(bal.on_hand_qty, if raw_val > ZERO { raw_val } else { ZERO });
    bal.total_value = new_val;
    bal.avg_unit_cost = new_avg;
    sqlx::query("UPDATE mise_stock_balances SET on_hand_qty=$1, reserved_qty=$2, total_value=$3, avg_unit_cost=$4, movement_version=movement_version+1, updated_at=$5 WHERE id=$6")
        .bind(bal.on_hand_qty).bind(bal.reserved_qty).bind(bal.total_value).bind(bal.avg_unit_cost).bind(now_upd).bind(bal.id)
        .execute(&mut **tx).await?;

    Ok((mov_id, unit_cost, total_cost, slices))
}

/// Issue exact in-transit batches linked to a specific transfer and line.
/// Never falls back to general FIFO by SKU across other transfers.
#[allow(clippy::too_many_arguments)]
pub async fn issue_transit_batches_tx(
    tx: &mut Transaction<'_, Postgres>,
    transit_loc: &LocationCtx,
    transfer_id: Uuid,
    transfer_number: &str,
    line_id: Uuid,
    product_id: Uuid,
    variant_id: Uuid,
    sku: &str,
    qty: Decimal,
    posted_at: Option<DateTime<Utc>>,
    actor_id: Option<Uuid>,
) -> AppResult<(Uuid, Decimal, Decimal, Vec<FifoSlice>)> {
    let qty_d = q4(qty);
    if qty_d <= ZERO {
        return Err(AppError::BadRequest(
            "Transit receive quantity must be greater than zero.".into(),
        ));
    }
    let trf_id_str = transfer_id.to_string();
    let line_id_str = line_id.to_string();
    let idem_key = format!("trf:{transfer_id}:{line_id}:transit_out");

    let mut bal = lock_or_create_balance_tx(tx, transit_loc, product_id, variant_id).await?;
    if bal.on_hand_qty < qty_d {
        return Err(AppError::ConflictJson(json!({
            "code": "ambiguous_transit_batches",
            "detail": format!("Insufficient transit balance for {sku} on transfer {transfer_number}."),
            "transfer": transfer_number,
            "transfer_id": trf_id_str,
            "line_id": line_id_str,
            "sku": sku,
            "expected_qty": fmt4(qty_d),
            "matched_qty": fmt4(bal.on_hand_qty),
            "action_required": "reconcile_transit",
        })));
    }

    type TransitBatchRow = (
        Uuid,
        String,
        Option<NaiveDate>,
        DateTime<Utc>,
        Option<Uuid>,
        Decimal,
        Decimal,
    );
    let mut batches: Vec<TransitBatchRow> = sqlx::query_as(
        "SELECT id, batch_number, expiry_date, received_at, supplier_id, remaining_qty, unit_cost
         FROM mise_stock_batches
         WHERE location_id=$1 AND variant_id=$2 AND remaining_qty > 0
           AND source_doc_type='stock_transfer' AND source_doc_id=$3 AND source_line_id=$4
         ORDER BY received_at ASC, created_at ASC, id ASC
         FOR UPDATE",
    )
    .bind(transit_loc.id)
    .bind(variant_id)
    .bind(&trf_id_str)
    .bind(&line_id_str)
    .fetch_all(&mut **tx)
    .await?;

    // Unambiguous legacy fallback: only if transfer has a single line for this variant and exact total qty matches.
    if batches.is_empty() {
        let same_var_lines: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM mise_stock_transfer_lines WHERE transfer_id=$1 AND variant_id=$2",
        )
        .bind(transfer_id)
        .bind(variant_id)
        .fetch_one(&mut **tx)
        .await?;
        if same_var_lines == 1 {
            let legacy: Vec<TransitBatchRow> = sqlx::query_as(
                "SELECT id, batch_number, expiry_date, received_at, supplier_id, remaining_qty, unit_cost
                 FROM mise_stock_batches
                 WHERE location_id=$1 AND variant_id=$2 AND remaining_qty > 0
                   AND source_doc_type='stock_transfer' AND source_doc_id=$3 AND source_line_id=''
                 ORDER BY received_at ASC, created_at ASC, id ASC
                 FOR UPDATE",
            )
            .bind(transit_loc.id)
            .bind(variant_id)
            .bind(&trf_id_str)
            .fetch_all(&mut **tx)
            .await?;
            let legacy_sum: Decimal = legacy.iter().fold(ZERO, |acc, b| q4(acc + b.5));
            if !legacy.is_empty() && legacy_sum == qty_d {
                batches = legacy;
            }
        }
    }

    let matched_sum: Decimal = batches.iter().fold(ZERO, |acc, b| q4(acc + b.5));
    if batches.is_empty() || matched_sum != qty_d {
        return Err(AppError::ConflictJson(json!({
            "code": "ambiguous_transit_batches",
            "detail": format!(
                "Cannot uniquely match transit batches for {sku} on transfer {transfer_number} (line {line_id_str}): expected {qty_d}, matched {matched_sum}. Manual reconciliation required."
            ),
            "transfer": transfer_number,
            "transfer_id": trf_id_str,
            "line_id": line_id_str,
            "sku": sku,
            "expected_qty": fmt4(qty_d),
            "matched_qty": fmt4(matched_sum),
            "action_required": "reconcile_transit",
        })));
    }

    let now_upd = Utc::now();
    let mut slices = Vec::with_capacity(batches.len());
    let mut total_cost = ZERO;
    for (bid, bnum, exp, rec_at, sup_id, rem_qty, ucost) in batches {
        let slice_cost = q4(rem_qty * ucost);
        sqlx::query("UPDATE mise_stock_batches SET remaining_qty=0, updated_at=$1 WHERE id=$2")
            .bind(now_upd)
            .bind(bid)
            .execute(&mut **tx)
            .await?;
        slices.push(FifoSlice {
            batch_id: bid,
            batch_number: bnum,
            expiry_date: exp,
            received_at: rec_at,
            supplier_id: sup_id,
            qty: rem_qty,
            unit_cost: ucost,
            total_cost: slice_cost,
        });
        total_cost = q4(total_cost + slice_cost);
    }

    let unit_cost = q4(total_cost / qty_d);
    let now = posted_at.unwrap_or(now_upd);
    let mov_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO mise_stock_movements
         (id, created_at, updated_at, organization_id, company_id, branch_id, warehouse_id, location_id, product_id, variant_id,
          movement_type, direction, qty, unit_cost, total_cost, reference_type, reference_id, reference_code,
          reversal_of_id, idempotency_key, notes, posted_at, created_by_id)
         VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,'transfer_out','out',$10,$11,$12,'stock_transfer_receive',$13,$14,NULL,$15,$16,$17,$18)",
    )
    .bind(mov_id).bind(now_upd).bind(transit_loc.organization_id).bind(transit_loc.company_id).bind(transit_loc.branch_id)
    .bind(transit_loc.warehouse_id).bind(transit_loc.id).bind(product_id).bind(variant_id)
    .bind(qty_d).bind(unit_cost).bind(total_cost).bind(&trf_id_str).bind(transfer_number)
    .bind(&idem_key).bind(format!("Transfer {transfer_number} transit out (line {line_id_str})"))
    .bind(now).bind(actor_id)
    .execute(&mut **tx).await?;

    for s in &slices {
        sqlx::query(
            "INSERT INTO mise_stock_movement_allocations (id, created_at, updated_at, movement_id, batch_id, qty, unit_cost, total_cost)
             VALUES ($1,$2,$2,$3,$4,$5,$6,$7)",
        )
        .bind(Uuid::new_v4()).bind(now_upd).bind(mov_id).bind(s.batch_id).bind(s.qty).bind(s.unit_cost).bind(s.total_cost)
        .execute(&mut **tx).await?;
    }

    bal.on_hand_qty = q4(bal.on_hand_qty - qty_d);
    let raw_val = q4(bal.total_value - total_cost);
    let (new_val, new_avg) = calc_avg(bal.on_hand_qty, if raw_val > ZERO { raw_val } else { ZERO });
    bal.total_value = new_val;
    bal.avg_unit_cost = new_avg;
    sqlx::query("UPDATE mise_stock_balances SET on_hand_qty=$1, total_value=$2, avg_unit_cost=$3, movement_version=movement_version+1, updated_at=$4 WHERE id=$5")
        .bind(bal.on_hand_qty).bind(bal.total_value).bind(bal.avg_unit_cost).bind(now_upd).bind(bal.id)
        .execute(&mut **tx).await?;

    Ok((mov_id, unit_cost, total_cost, slices))
}

async fn require_wh_perm(
    state: &AppState,
    user: &AuthUser,
    warehouse_id: Uuid,
    perm_code: &str,
) -> AppResult<mise_core::tenancy::WarehouseScope> {
    let scope = assert_warehouse_access(&state.pool, user, warehouse_id).await?;
    if !user_has_permission(
        &state.pool,
        user.id,
        perm_code,
        Some(scope.organization_id),
        Some(scope.branch_id),
    )
    .await?
    {
        if let Err(e) = record_audit_event(
            &state.pool,
            "access.denied",
            "inventory",
            &warehouse_id.to_string(),
            Some(user.id),
            &user.email,
            Some(scope.organization_id),
            Some(scope.company_id),
            Some(scope.branch_id),
            json!({"missing_permission": perm_code}),
        )
        .await
        {
            tracing::error!(error = %e, "failed to record access.denied audit event");
        }
        return Err(AppError::Forbidden(format!(
            "Permission '{perm_code}' is required."
        )));
    }
    Ok(scope)
}

async fn scoped_warehouses(
    state: &AppState,
    user: &AuthUser,
    perm_code: &str,
    branch_id: Option<&str>,
    warehouse_id: Option<&str>,
) -> AppResult<Vec<mise_core::tenancy::WarehouseScope>> {
    if let Some(raw_wh) = warehouse_id.filter(|s| !s.is_empty()) {
        let wid = parse_uuid_param(raw_wh, "warehouse_id")?;
        return Ok(vec![require_wh_perm(state, user, wid, perm_code).await?]);
    }
    let br_ids = if let Some(raw_br) = branch_id.filter(|s| !s.is_empty()) {
        let bid = parse_uuid_param(raw_br, "branch_id")?;
        assert_branch_access(&state.pool, user, bid).await?;
        vec![bid]
    } else {
        get_accessible_branch_ids(&state.pool, user.id, None, None).await?
    };
    if br_ids.is_empty() {
        return Ok(vec![]);
    }
    let rows: Vec<(Uuid, Uuid, Uuid, Uuid)> = sqlx::query_as(
        "SELECT id, organization_id, company_id, branch_id FROM mise_warehouses WHERE branch_id = ANY($1) AND is_active=true ORDER BY name",
    ).bind(&br_ids).fetch_all(&state.pool).await?;
    let mut allowed = Vec::new();
    for (id, oid, cid, bid) in &rows {
        if user_has_permission(&state.pool, user.id, perm_code, Some(*oid), Some(*bid)).await? {
            allowed.push(mise_core::tenancy::WarehouseScope {
                id: *id,
                organization_id: *oid,
                company_id: *cid,
                branch_id: *bid,
            });
        }
    }
    if !rows.is_empty() && allowed.is_empty() {
        return Err(AppError::Forbidden(format!(
            "Permission '{perm_code}' is required."
        )));
    }
    Ok(allowed)
}

async fn can_view_cost_wh(
    state: &AppState,
    user_id: Uuid,
    warehouses: &[mise_core::tenancy::WarehouseScope],
) -> AppResult<bool> {
    if warehouses.is_empty() {
        return Ok(false);
    }
    for w in warehouses {
        if !user_has_permission(
            &state.pool,
            user_id,
            "finance.view_cost",
            Some(w.organization_id),
            Some(w.branch_id),
        )
        .await?
        {
            return Ok(false);
        }
    }
    Ok(true)
}

#[derive(sqlx::FromRow)]
struct MovementDtoRow {
    id: Uuid,
    branch_id: Uuid,
    warehouse_id: Uuid,
    warehouse_name: String,
    location_id: Uuid,
    location_code: String,
    product_id: Uuid,
    product_name: String,
    variant_id: Uuid,
    variant_sku: String,
    variant_name: String,
    movement_type: String,
    direction: String,
    qty: Decimal,
    unit_cost: Decimal,
    total_cost: Decimal,
    reference_type: String,
    reference_id: String,
    reference_code: String,
    reversal_of_id: Option<Uuid>,
    notes: String,
    posted_at: DateTime<Utc>,
    created_by_email: Option<String>,
}

async fn fetch_movement_dto(
    state: &AppState,
    mov_id: Uuid,
    include_cost: bool,
) -> AppResult<Value> {
    let r: MovementDtoRow = sqlx::query_as(
        "SELECT m.id, m.branch_id, m.warehouse_id, w.name AS warehouse_name, m.location_id, l.code AS location_code,
                m.product_id, p.name AS product_name, m.variant_id, v.sku AS variant_sku, v.name AS variant_name,
                m.movement_type, m.direction, m.qty, m.unit_cost, m.total_cost, m.reference_type, m.reference_id, m.reference_code,
                m.reversal_of_id, m.notes, m.posted_at, u.email AS created_by_email
         FROM mise_stock_movements m
         JOIN mise_warehouses w ON w.id = m.warehouse_id
         JOIN mise_stock_locations l ON l.id = m.location_id
         JOIN mise_products p ON p.id = m.product_id
         JOIN mise_product_variants v ON v.id = m.variant_id
         LEFT JOIN mise_users u ON u.id = m.created_by_id
         WHERE m.id = $1",
    ).bind(mov_id).fetch_one(&state.pool).await?;

    type MovAllocRow = (
        Uuid,
        Uuid,
        String,
        Option<NaiveDate>,
        Decimal,
        Decimal,
        Decimal,
    );
    let alloc_rows: Vec<MovAllocRow> = sqlx::query_as(
        "SELECT a.id, a.batch_id, b.batch_number, b.expiry_date, a.qty, a.unit_cost, a.total_cost
         FROM mise_stock_movement_allocations a JOIN mise_stock_batches b ON b.id = a.batch_id
         WHERE a.movement_id = $1 ORDER BY b.received_at, b.created_at, b.id",
    )
    .bind(mov_id)
    .fetch_all(&state.pool)
    .await?;
    let allocs: Vec<Value> = alloc_rows
        .into_iter()
        .map(|a| {
            let mut ao = json!({
                "id": a.0, "batch": a.1, "batch_number": a.2, "expiry_date": a.3,
                "qty": fmt4(a.4), "unit_cost": fmt4(a.5), "total_cost": fmt4(a.6),
            });
            if !include_cost {
                strip_keys(&mut ao, &["unit_cost", "total_cost"]);
            }
            ao
        })
        .collect();

    let mut obj = json!({
        "id": r.id, "branch": r.branch_id, "warehouse": r.warehouse_id, "warehouse_name": r.warehouse_name,
        "location": r.location_id, "location_code": r.location_code,
        "product": r.product_id, "product_name": r.product_name, "variant": r.variant_id, "variant_sku": r.variant_sku, "variant_name": r.variant_name,
        "movement_type": r.movement_type, "direction": r.direction, "qty": fmt4(r.qty), "unit_cost": fmt4(r.unit_cost), "total_cost": fmt4(r.total_cost),
        "reference_type": r.reference_type, "reference_id": r.reference_id, "reference_code": r.reference_code, "reversal_of": r.reversal_of_id,
        "notes": r.notes, "posted_at": r.posted_at, "created_by_email": r.created_by_email, "batch_allocations": allocs,
    });
    if !include_cost {
        strip_keys(&mut obj, &["unit_cost", "total_cost"]);
    }
    Ok(obj)
}

#[derive(sqlx::FromRow)]
struct BatchDtoRow {
    id: Uuid,
    warehouse_id: Uuid,
    warehouse_name: String,
    location_id: Uuid,
    location_code: String,
    location_type: String,
    product_id: Uuid,
    product_name: String,
    variant_id: Uuid,
    variant_sku: String,
    variant_name: String,
    batch_number: String,
    received_at: DateTime<Utc>,
    expiry_date: Option<NaiveDate>,
    unit_cost: Decimal,
    initial_qty: Decimal,
    remaining_qty: Decimal,
    source_doc_type: String,
    source_doc_id: String,
    is_quarantined: bool,
    is_damaged: bool,
}

async fn fetch_batch_dto(state: &AppState, batch_id: Uuid, include_cost: bool) -> AppResult<Value> {
    let r: BatchDtoRow = sqlx::query_as(
        "SELECT b.id, b.warehouse_id, w.name AS warehouse_name, b.location_id, l.code AS location_code, l.location_type,
                b.product_id, p.name AS product_name, b.variant_id, v.sku AS variant_sku, v.name AS variant_name,
                b.batch_number, b.received_at, b.expiry_date, b.unit_cost, b.initial_qty, b.remaining_qty,
                b.source_doc_type, b.source_doc_id, b.is_quarantined, b.is_damaged
         FROM mise_stock_batches b
         JOIN mise_warehouses w ON w.id = b.warehouse_id
         JOIN mise_stock_locations l ON l.id = b.location_id
         JOIN mise_products p ON p.id = b.product_id
         JOIN mise_product_variants v ON v.id = b.variant_id
         WHERE b.id = $1",
    ).bind(batch_id).fetch_one(&state.pool).await?;
    let mut obj = json!({
        "id": r.id, "warehouse": r.warehouse_id, "warehouse_name": r.warehouse_name, "location": r.location_id, "location_code": r.location_code, "location_type": r.location_type,
        "product": r.product_id, "product_name": r.product_name, "variant": r.variant_id, "variant_sku": r.variant_sku, "variant_name": r.variant_name,
        "batch_number": r.batch_number, "received_at": r.received_at, "expiry_date": r.expiry_date,
        "unit_cost": fmt4(r.unit_cost), "initial_qty": fmt4(r.initial_qty), "remaining_qty": fmt4(r.remaining_qty),
        "remaining_value": fmt4(r.remaining_qty * r.unit_cost),
        "source_doc_type": r.source_doc_type, "source_doc_id": r.source_doc_id, "is_quarantined": r.is_quarantined, "is_damaged": r.is_damaged,
    });
    if !include_cost {
        strip_keys(&mut obj, &["unit_cost", "remaining_value"]);
    }
    Ok(obj)
}

#[derive(Debug, Deserialize)]
pub struct InvQuery {
    pub branch_id: Option<String>,
    pub warehouse_id: Option<String>,
    pub location_type: Option<String>,
    pub movement_type: Option<String>,
    pub variant_id: Option<String>,
    pub variant_ids: Option<String>,
    pub only_available: Option<String>,
    pub low_stock: Option<String>,
    pub status: Option<String>,
    pub search: Option<String>,
    pub page: Option<i64>,
    pub page_size: Option<i64>,
}

pub async fn locations_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<InvQuery>,
) -> AppResult<Json<Vec<Value>>> {
    let user = state.require_user(&headers).await?;
    let whs = scoped_warehouses(
        &state,
        &user,
        "inventory.view",
        q.branch_id.as_deref(),
        q.warehouse_id.as_deref(),
    )
    .await?;
    if whs.is_empty() {
        return Ok(Json(vec![]));
    }
    let mut tx = state.pool.begin().await?;
    for w in &whs {
        ensure_warehouse_locations_tx(&mut tx, w.id).await?;
    }
    tx.commit().await?;
    let wh_ids: Vec<Uuid> = whs.into_iter().map(|w| w.id).collect();
    #[allow(clippy::type_complexity)]
    let rows: Vec<(Uuid, Uuid, Uuid, Uuid, String, Uuid, String, String, String, String, String, bool, bool, bool)> = sqlx::query_as(
        "SELECT l.id, l.organization_id, l.company_id, l.branch_id, b.name, l.warehouse_id, w.name, w.code,
                l.code, l.name, l.location_type, l.is_sellable, l.is_default, l.is_active
         FROM mise_stock_locations l
         JOIN mise_warehouses w ON w.id = l.warehouse_id
         JOIN mise_branches b ON b.id = l.branch_id
         WHERE l.warehouse_id = ANY($1) AND l.is_active = true
         ORDER BY w.name, l.is_default DESC, l.code",
    ).bind(&wh_ids).fetch_all(&state.pool).await?;
    Ok(Json(rows.into_iter().map(|r| json!({
        "id": r.0, "organization": r.1, "company": r.2, "branch": r.3, "branch_name": r.4,
        "warehouse": r.5, "warehouse_name": r.6, "warehouse_code": r.7, "code": r.8, "name": r.9,
        "location_type": r.10, "is_sellable": r.11, "is_default": r.12, "is_active": r.13,
    })).collect()))
}

pub async fn balances_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<InvQuery>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let whs = scoped_warehouses(
        &state,
        &user,
        "inventory.view",
        q.branch_id.as_deref(),
        q.warehouse_id.as_deref(),
    )
    .await?;
    let page = q.page.unwrap_or(1).max(1);
    let page_size = q.page_size.unwrap_or(20).clamp(1, 100);
    let offset = (page - 1) * page_size;
    if whs.is_empty() {
        return Ok(Json(paginated_response(
            0,
            page,
            page_size,
            vec![],
            "/api/v1/inventory/balances/",
        )));
    }
    let include_cost = can_view_cost_wh(&state, user.id, &whs).await?;
    let wh_ids: Vec<Uuid> = whs.into_iter().map(|w| w.id).collect();
    let search = q.search.as_deref().unwrap_or("").trim().to_string();
    let loc_type = q
        .location_type
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let low_stock = q.low_stock.as_deref() == Some("true");
    let variant_ids_filter: Option<Vec<Uuid>> = if let Some(ref raw_ids) = q.variant_ids {
        let parts: Vec<&str> = raw_ids
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .take(100)
            .collect();
        if parts.is_empty() {
            None
        } else {
            let mut parsed = Vec::with_capacity(parts.len());
            for p in parts {
                parsed.push(parse_uuid_param(p, "variant_ids")?);
            }
            Some(parsed)
        }
    } else {
        None
    };

    let push_f = |qb: &mut QueryBuilder<'_, Postgres>| {
        qb.push(" WHERE sb.warehouse_id = ANY(")
            .push_bind(wh_ids.clone())
            .push(")");
        if let Some(ref lt) = loc_type {
            qb.push(" AND l.location_type = ").push_bind(lt.clone());
        }
        if let Some(ref vids) = variant_ids_filter {
            qb.push(" AND sb.variant_id = ANY(")
                .push_bind(vids.clone())
                .push(")");
        }
        if !search.is_empty() {
            let pat = format!("%{search}%");
            qb.push(" AND (p.name ILIKE ")
                .push_bind(pat.clone())
                .push(" OR p.sku ILIKE ")
                .push_bind(pat.clone())
                .push(" OR v.sku ILIKE ")
                .push_bind(pat.clone())
                .push(" OR v.name ILIKE ")
                .push_bind(pat)
                .push(")");
        }
        if low_stock {
            qb.push(" AND l.location_type = 'main' AND ((v.min_stock_qty IS NOT NULL AND v.min_stock_qty > 0 AND sb.on_hand_qty < v.min_stock_qty) OR (v.min_stock_qty IS NULL AND p.min_stock_qty > 0 AND sb.on_hand_qty < p.min_stock_qty))");
        }
    };
    let mut cqb = QueryBuilder::<Postgres>::new(
        "SELECT COUNT(*) FROM mise_stock_balances sb JOIN mise_stock_locations l ON l.id = sb.location_id JOIN mise_products p ON p.id = sb.product_id JOIN mise_product_variants v ON v.id = sb.variant_id",
    );
    push_f(&mut cqb);
    let total: i64 = cqb.build_query_scalar().fetch_one(&state.pool).await?;

    #[derive(sqlx::FromRow)]
    struct BalanceRowDto {
        id: Uuid,
        branch_id: Uuid,
        warehouse_id: Uuid,
        warehouse_name: String,
        warehouse_code: String,
        location_id: Uuid,
        location_code: String,
        location_type: String,
        product_id: Uuid,
        product_name: String,
        product_sku: String,
        variant_id: Uuid,
        variant_sku: String,
        variant_name: String,
        uom_symbol: String,
        on_hand_qty: Decimal,
        reserved_qty: Decimal,
        min_stock_qty: Decimal,
        total_value: Decimal,
        avg_unit_cost: Decimal,
        updated_at: DateTime<Utc>,
    }

    let mut qb = QueryBuilder::<Postgres>::new(
        "SELECT sb.id, sb.branch_id, sb.warehouse_id, w.name AS warehouse_name, w.code AS warehouse_code,
                sb.location_id, l.code AS location_code, l.location_type,
                sb.product_id, p.name AS product_name, p.sku AS product_sku,
                sb.variant_id, v.sku AS variant_sku, v.name AS variant_name, u.symbol AS uom_symbol,
                sb.on_hand_qty, sb.reserved_qty, COALESCE(v.min_stock_qty, p.min_stock_qty) AS min_stock_qty,
                sb.total_value, sb.avg_unit_cost, sb.updated_at
         FROM mise_stock_balances sb
         JOIN mise_warehouses w ON w.id = sb.warehouse_id
         JOIN mise_stock_locations l ON l.id = sb.location_id
         JOIN mise_products p ON p.id = sb.product_id
         JOIN mise_uoms u ON u.id = p.base_uom_id
         JOIN mise_product_variants v ON v.id = sb.variant_id",
    );
    push_f(&mut qb);
    qb.push(" ORDER BY w.name, v.sku LIMIT ")
        .push_bind(page_size)
        .push(" OFFSET ")
        .push_bind(offset);

    let rows: Vec<BalanceRowDto> = qb.build_query_as().fetch_all(&state.pool).await?;
    let results: Vec<Value> = rows.into_iter().map(|r| {
        let is_low = r.location_type == "main" && r.min_stock_qty > ZERO && r.on_hand_qty < r.min_stock_qty;
        let mut obj = json!({
            "id": r.id, "branch": r.branch_id, "warehouse": r.warehouse_id, "warehouse_name": r.warehouse_name, "warehouse_code": r.warehouse_code,
            "location": r.location_id, "location_code": r.location_code, "location_type": r.location_type,
            "product": r.product_id, "product_name": r.product_name, "product_sku": r.product_sku, "variant": r.variant_id, "variant_sku": r.variant_sku, "variant_name": r.variant_name,
            "uom_symbol": r.uom_symbol, "on_hand_qty": fmt4(r.on_hand_qty), "reserved_qty": fmt4(r.reserved_qty),
            "available_qty": fmt4(r.on_hand_qty - r.reserved_qty), "min_stock_qty": fmt4(r.min_stock_qty), "is_low_stock": is_low,
            "total_value": fmt4(r.total_value), "avg_unit_cost": fmt4(r.avg_unit_cost), "updated_at": r.updated_at,
        });
        if !include_cost { strip_keys(&mut obj, &["total_value", "avg_unit_cost"]); }
        obj
    }).collect();
    Ok(Json(paginated_response(
        total,
        page,
        page_size,
        results,
        "/api/v1/inventory/balances/",
    )))
}

pub async fn batches_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<InvQuery>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let whs = scoped_warehouses(
        &state,
        &user,
        "inventory.view",
        q.branch_id.as_deref(),
        q.warehouse_id.as_deref(),
    )
    .await?;
    let page = q.page.unwrap_or(1).max(1);
    let page_size = q.page_size.unwrap_or(20).clamp(1, 100);
    let offset = (page - 1) * page_size;
    if whs.is_empty() {
        return Ok(Json(paginated_response(
            0,
            page,
            page_size,
            vec![],
            "/api/v1/inventory/batches/",
        )));
    }
    let include_cost = can_view_cost_wh(&state, user.id, &whs).await?;
    let wh_ids: Vec<Uuid> = whs.into_iter().map(|w| w.id).collect();
    let var_id = if let Some(ref s) = q.variant_id {
        if !s.is_empty() {
            Some(parse_uuid_param(s, "variant_id")?)
        } else {
            None
        }
    } else {
        None
    };
    let only_avail = q.only_available.as_deref() == Some("true");
    let total: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM mise_stock_batches WHERE warehouse_id = ANY($1) AND ($2::uuid IS NULL OR variant_id=$2) AND ($3 = false OR remaining_qty > 0)",
    ).bind(&wh_ids).bind(var_id).bind(only_avail).fetch_one(&state.pool).await?;
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM mise_stock_batches WHERE warehouse_id = ANY($1) AND ($2::uuid IS NULL OR variant_id=$2) AND ($3 = false OR remaining_qty > 0)
         ORDER BY received_at ASC, created_at ASC, id ASC LIMIT $4 OFFSET $5",
    ).bind(&wh_ids).bind(var_id).bind(only_avail).bind(page_size).bind(offset).fetch_all(&state.pool).await?;
    let mut results = Vec::with_capacity(ids.len());
    for id in ids {
        results.push(fetch_batch_dto(&state, id, include_cost).await?);
    }
    Ok(Json(paginated_response(
        total,
        page,
        page_size,
        results,
        "/api/v1/inventory/batches/",
    )))
}

pub async fn movements_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<InvQuery>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let whs = scoped_warehouses(
        &state,
        &user,
        "inventory.view",
        q.branch_id.as_deref(),
        q.warehouse_id.as_deref(),
    )
    .await?;
    let page = q.page.unwrap_or(1).max(1);
    let page_size = q.page_size.unwrap_or(20).clamp(1, 100);
    let offset = (page - 1) * page_size;
    if whs.is_empty() {
        return Ok(Json(paginated_response(
            0,
            page,
            page_size,
            vec![],
            "/api/v1/inventory/movements/",
        )));
    }
    let include_cost = can_view_cost_wh(&state, user.id, &whs).await?;
    let wh_ids: Vec<Uuid> = whs.into_iter().map(|w| w.id).collect();
    let mtype = q
        .movement_type
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let var_id = if let Some(ref s) = q.variant_id {
        if !s.is_empty() {
            Some(parse_uuid_param(s, "variant_id")?)
        } else {
            None
        }
    } else {
        None
    };
    let pat = q
        .search
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{s}%"));
    let total: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM mise_stock_movements m
         JOIN mise_products p ON p.id = m.product_id JOIN mise_product_variants v ON v.id = m.variant_id
         WHERE m.warehouse_id = ANY($1) AND ($2::text IS NULL OR m.movement_type=$2)
           AND ($3::uuid IS NULL OR m.variant_id=$3)
           AND ($4::text IS NULL OR p.name ILIKE $4 OR v.sku ILIKE $4 OR m.reference_code ILIKE $4)",
    ).bind(&wh_ids).bind(&mtype).bind(var_id).bind(&pat).fetch_one(&state.pool).await?;
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT m.id FROM mise_stock_movements m
         JOIN mise_products p ON p.id = m.product_id JOIN mise_product_variants v ON v.id = m.variant_id
         WHERE m.warehouse_id = ANY($1) AND ($2::text IS NULL OR m.movement_type=$2)
           AND ($3::uuid IS NULL OR m.variant_id=$3)
           AND ($4::text IS NULL OR p.name ILIKE $4 OR v.sku ILIKE $4 OR m.reference_code ILIKE $4)
         ORDER BY m.posted_at DESC, m.created_at DESC LIMIT $5 OFFSET $6",
    ).bind(&wh_ids).bind(&mtype).bind(var_id).bind(&pat).bind(page_size).bind(offset).fetch_all(&state.pool).await?;
    let mut results = Vec::with_capacity(ids.len());
    for id in ids {
        results.push(fetch_movement_dto(&state, id, include_cost).await?);
    }
    Ok(Json(paginated_response(
        total,
        page,
        page_size,
        results,
        "/api/v1/inventory/movements/",
    )))
}

pub async fn movement_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let mid = parse_uuid_param(&id, "id")?;
    let wh_id: Option<Uuid> =
        sqlx::query_scalar("SELECT warehouse_id FROM mise_stock_movements WHERE id=$1")
            .bind(mid)
            .fetch_optional(&state.pool)
            .await?;
    let wh_id = wh_id.ok_or_else(|| AppError::NotFound("Stock movement not found.".into()))?;
    let scope = require_wh_perm(&state, &user, wh_id, "inventory.view").await?;
    let include_cost = user_has_permission(
        &state.pool,
        user.id,
        "finance.view_cost",
        Some(scope.organization_id),
        Some(scope.branch_id),
    )
    .await?;
    Ok(Json(fetch_movement_dto(&state, mid, include_cost).await?))
}

pub async fn movement_immutable_reject(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Response> {
    let user = state.require_user(&headers).await?;
    let mid = parse_uuid_param(&id, "id")?;
    let wh_id: Option<Uuid> =
        sqlx::query_scalar("SELECT warehouse_id FROM mise_stock_movements WHERE id=$1")
            .bind(mid)
            .fetch_optional(&state.pool)
            .await?;
    let wh_id = wh_id.ok_or_else(|| AppError::NotFound("Stock movement not found.".into()))?;
    let _ = require_wh_perm(&state, &user, wh_id, "inventory.view").await?;
    Ok((StatusCode::CONFLICT, Json(json!({ "detail": "Posted stock movements are immutable. Create a linked adjustment instead." }))).into_response())
}

use axum::response::{IntoResponse, Response};

pub async fn direct_receive(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let wh_id = parse_uuid_param(
        body.get("warehouse").and_then(|v| v.as_str()).unwrap_or(""),
        "warehouse",
    )?;
    let scope = require_wh_perm(&state, &user, wh_id, "inventory.manage").await?;
    let var_id = parse_uuid_param(
        body.get("variant").and_then(|v| v.as_str()).unwrap_or(""),
        "variant",
    )?;
    let qty = parse_decimal_field(body.get("qty").unwrap_or(&json!("0")), "qty")
        .map_err(AppError::BadRequest)?;
    let expiry = match body
        .get("expiry_date")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        Some(s) => Some(
            NaiveDate::parse_from_str(s, "%Y-%m-%d")
                .map_err(|_| AppError::field_error("expiry_date", "Date must be YYYY-MM-DD."))?,
        ),
        None => None,
    };
    let batch_num = body
        .get("batch_number")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let idem = body
        .get("idempotency_key")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let notes = body.get("notes").and_then(|v| v.as_str()).unwrap_or("");

    let mut tx = state.pool.begin().await?;
    let loc_id = if let Some(s) = body
        .get("location")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        let lid = parse_uuid_param(s, "location")?;
        let lwh: Option<Uuid> =
            sqlx::query_scalar("SELECT warehouse_id FROM mise_stock_locations WHERE id=$1")
                .bind(lid)
                .fetch_optional(&mut *tx)
                .await?;
        if lwh != Some(wh_id) {
            return Err(AppError::NotFound(
                "Location not found in warehouse.".into(),
            ));
        }
        lid
    } else {
        get_default_location_tx(&mut tx, wh_id, "main").await?
    };
    let loc = load_location_ctx_tx(&mut tx, loc_id).await?;
    let (prod_id, _, sku, eff_cost) = validate_variant_tx(&mut tx, var_id, loc.company_id).await?;
    let unit_cost = if let Some(v) = body.get("unit_cost") {
        parse_decimal_field(v, "unit_cost").map_err(AppError::BadRequest)?
    } else {
        eff_cost
    };
    let (mov_id, batch_id, _, _) = receive_stock_tx(
        &mut tx,
        &loc,
        prod_id,
        var_id,
        qty,
        unit_cost,
        "receipt",
        batch_num,
        expiry,
        None,
        None,
        "",
        "",
        "",
        idem,
        notes,
        Some(user.id),
    )
    .await?;
    record_audit_event_tx(
        &mut tx,
        "inventory.receipt",
        "stock_movement",
        &mov_id.to_string(),
        Some(user.id),
        &user.email,
        Some(scope.organization_id),
        Some(scope.company_id),
        Some(scope.branch_id),
        json!({"sku": sku, "qty": fmt4(qty)}),
    )
    .await?;
    tx.commit().await?;
    let include_cost = user_has_permission(
        &state.pool,
        user.id,
        "finance.view_cost",
        Some(scope.organization_id),
        Some(scope.branch_id),
    )
    .await?;
    let batch_val = if batch_id.is_nil() {
        Value::Null
    } else {
        fetch_batch_dto(&state, batch_id, include_cost).await?
    };
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "movement": fetch_movement_dto(&state, mov_id, include_cost).await?,
            "batch": batch_val,
        })),
    ))
}

pub async fn direct_issue(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let wh_id = parse_uuid_param(
        body.get("warehouse").and_then(|v| v.as_str()).unwrap_or(""),
        "warehouse",
    )?;
    let scope = require_wh_perm(&state, &user, wh_id, "inventory.manage").await?;
    let var_id = parse_uuid_param(
        body.get("variant").and_then(|v| v.as_str()).unwrap_or(""),
        "variant",
    )?;
    let qty = parse_decimal_field(body.get("qty").unwrap_or(&json!("0")), "qty")
        .map_err(AppError::BadRequest)?;
    let idem = body
        .get("idempotency_key")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let notes = body.get("notes").and_then(|v| v.as_str()).unwrap_or("");

    let mut tx = state.pool.begin().await?;
    let loc_id = if let Some(s) = body
        .get("location")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        let lid = parse_uuid_param(s, "location")?;
        let lwh: Option<Uuid> =
            sqlx::query_scalar("SELECT warehouse_id FROM mise_stock_locations WHERE id=$1")
                .bind(lid)
                .fetch_optional(&mut *tx)
                .await?;
        if lwh != Some(wh_id) {
            return Err(AppError::NotFound(
                "Location not found in warehouse.".into(),
            ));
        }
        lid
    } else {
        get_default_location_tx(&mut tx, wh_id, "main").await?
    };
    let loc = load_location_ctx_tx(&mut tx, loc_id).await?;
    let (prod_id, _, sku, _) = validate_variant_tx(&mut tx, var_id, loc.company_id).await?;
    let (mov_id, _, _, slices) = issue_stock_fifo_tx(
        &mut tx,
        &loc,
        prod_id,
        var_id,
        &sku,
        qty,
        "issue",
        "",
        "",
        "",
        idem,
        false,
        false,
        None,
        notes,
        Some(user.id),
    )
    .await?;
    record_audit_event_tx(
        &mut tx,
        "inventory.issue",
        "stock_movement",
        &mov_id.to_string(),
        Some(user.id),
        &user.email,
        Some(scope.organization_id),
        Some(scope.company_id),
        Some(scope.branch_id),
        json!({"sku": sku, "qty": fmt4(qty), "batches_used": slices.len()}),
    )
    .await?;
    tx.commit().await?;
    let include_cost = user_has_permission(
        &state.pool,
        user.id,
        "finance.view_cost",
        Some(scope.organization_id),
        Some(scope.branch_id),
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(fetch_movement_dto(&state, mov_id, include_cost).await?),
    ))
}

// ---------- Reservations ----------

#[derive(sqlx::FromRow)]
struct ReservationDtoRow {
    id: Uuid,
    warehouse_id: Uuid,
    warehouse_name: String,
    location_id: Uuid,
    location_code: String,
    product_id: Uuid,
    product_name: String,
    variant_id: Uuid,
    variant_sku: String,
    qty: Decimal,
    status: String,
    reference_type: String,
    reference_id: String,
    idempotency_key: String,
    notes: String,
    expires_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
    released_at: Option<DateTime<Utc>>,
}

async fn fetch_reservation_dto(state: &AppState, id: Uuid) -> AppResult<Value> {
    let r: ReservationDtoRow = sqlx::query_as(
        "SELECT r.id, r.warehouse_id, w.name AS warehouse_name, r.location_id, l.code AS location_code,
                r.product_id, p.name AS product_name, r.variant_id, v.sku AS variant_sku,
                r.qty, r.status, r.reference_type, r.reference_id, r.idempotency_key, r.notes, r.expires_at, r.created_at, r.released_at
         FROM mise_stock_reservations r
         JOIN mise_warehouses w ON w.id = r.warehouse_id JOIN mise_stock_locations l ON l.id = r.location_id
         JOIN mise_products p ON p.id = r.product_id JOIN mise_product_variants v ON v.id = r.variant_id
         WHERE r.id = $1",
    ).bind(id).fetch_one(&state.pool).await?;
    Ok(json!({
        "id": r.id, "warehouse": r.warehouse_id, "warehouse_name": r.warehouse_name, "location": r.location_id, "location_code": r.location_code,
        "product": r.product_id, "product_name": r.product_name, "variant": r.variant_id, "variant_sku": r.variant_sku, "qty": fmt4(r.qty),
        "status": r.status, "reference_type": r.reference_type, "reference_id": r.reference_id, "idempotency_key": r.idempotency_key,
        "notes": r.notes, "expires_at": r.expires_at, "created_at": r.created_at, "released_at": r.released_at,
    }))
}

pub async fn reservations_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<InvQuery>,
) -> AppResult<Json<Vec<Value>>> {
    let user = state.require_user(&headers).await?;
    let whs = scoped_warehouses(
        &state,
        &user,
        "inventory.view",
        q.branch_id.as_deref(),
        q.warehouse_id.as_deref(),
    )
    .await?;
    if whs.is_empty() {
        return Ok(Json(vec![]));
    }
    let wh_ids: Vec<Uuid> = whs.into_iter().map(|w| w.id).collect();
    let st = q
        .status
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM mise_stock_reservations WHERE warehouse_id = ANY($1) AND ($2::text IS NULL OR status=$2) ORDER BY created_at DESC",
    ).bind(&wh_ids).bind(st).fetch_all(&state.pool).await?;
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        out.push(fetch_reservation_dto(&state, id).await?);
    }
    Ok(Json(out))
}

pub async fn reservations_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let wh_id = parse_uuid_param(
        body.get("warehouse").and_then(|v| v.as_str()).unwrap_or(""),
        "warehouse",
    )?;
    let scope = require_wh_perm(&state, &user, wh_id, "inventory.manage").await?;
    let var_id = parse_uuid_param(
        body.get("variant").and_then(|v| v.as_str()).unwrap_or(""),
        "variant",
    )?;
    let qty_d = q4(
        parse_decimal_field(body.get("qty").unwrap_or(&json!("0")), "qty")
            .map_err(AppError::BadRequest)?,
    );
    if qty_d <= ZERO {
        return Err(AppError::BadRequest(
            "Reservation quantity must be greater than zero.".into(),
        ));
    }
    let ref_type = body
        .get("reference_type")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let ref_id = body
        .get("reference_id")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let idem = body
        .get("idempotency_key")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let notes = body.get("notes").and_then(|v| v.as_str()).unwrap_or("");

    let mut tx = state.pool.begin().await?;
    let loc_id = if let Some(s) = body
        .get("location")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        let lid = parse_uuid_param(s, "location")?;
        let lwh: Option<Uuid> =
            sqlx::query_scalar("SELECT warehouse_id FROM mise_stock_locations WHERE id=$1")
                .bind(lid)
                .fetch_optional(&mut *tx)
                .await?;
        if lwh != Some(wh_id) {
            return Err(AppError::NotFound(
                "Location not found in warehouse.".into(),
            ));
        }
        lid
    } else {
        get_default_location_tx(&mut tx, wh_id, "main").await?
    };
    let loc = load_location_ctx_tx(&mut tx, loc_id).await?;
    let (prod_id, _, sku, _) = validate_variant_tx(&mut tx, var_id, loc.company_id).await?;

    if !idem.is_empty() {
        let existing: Option<(Uuid, Uuid, Uuid, Uuid, Decimal, String, String)> = sqlx::query_as(
            "SELECT id, location_id, product_id, variant_id, qty, reference_type, reference_id
             FROM mise_stock_reservations WHERE organization_id=$1 AND idempotency_key=$2 LIMIT 1",
        )
        .bind(loc.organization_id)
        .bind(idem)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some((eid, eloc, eprod, evar, eqty, ert, erid)) = existing {
            if eloc != loc.id
                || eprod != prod_id
                || evar != var_id
                || eqty != qty_d
                || ert != ref_type
                || erid != ref_id
            {
                return Err(AppError::Conflict(format!(
                    "Idempotency key '{idem}' was already used for a different reservation."
                )));
            }
            tx.commit().await?;
            return Ok((
                StatusCode::CREATED,
                Json(fetch_reservation_dto(&state, eid).await?),
            ));
        }
    }

    let bal = lock_or_create_balance_tx(&mut tx, &loc, prod_id, var_id).await?;
    let available = q4(bal.on_hand_qty - bal.reserved_qty);
    if available < qty_d {
        return Err(AppError::Conflict(format!(
            "Cannot reserve {qty_d} of {sku}; available={available}."
        )));
    }
    let now = Utc::now();
    sqlx::query("UPDATE mise_stock_balances SET reserved_qty=$1, updated_at=$2 WHERE id=$3")
        .bind(q4(bal.reserved_qty + qty_d))
        .bind(now)
        .bind(bal.id)
        .execute(&mut *tx)
        .await?;
    let res_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO mise_stock_reservations
         (id, created_at, updated_at, organization_id, company_id, branch_id, warehouse_id, location_id, product_id, variant_id,
          qty, status, reference_type, reference_id, idempotency_key, notes, expires_at, released_at, created_by_id, released_by_id)
         VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,$10,'active',$11,$12,$13,$14,NULL,NULL,$15,NULL)",
    ).bind(res_id).bind(now).bind(loc.organization_id).bind(loc.company_id).bind(loc.branch_id)
     .bind(loc.warehouse_id).bind(loc.id).bind(prod_id).bind(var_id).bind(qty_d)
     .bind(ref_type).bind(ref_id).bind(idem).bind(notes).bind(user.id).execute(&mut *tx).await?;
    record_audit_event_tx(
        &mut tx,
        "inventory.reserved",
        "stock_reservation",
        &res_id.to_string(),
        Some(user.id),
        &user.email,
        Some(scope.organization_id),
        Some(scope.company_id),
        Some(scope.branch_id),
        json!({"sku": sku, "qty": fmt4(qty_d)}),
    )
    .await?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(fetch_reservation_dto(&state, res_id).await?),
    ))
}

pub async fn reservation_release(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let res_id = parse_uuid_param(&id, "id")?;
    let wh_id: Option<Uuid> =
        sqlx::query_scalar("SELECT warehouse_id FROM mise_stock_reservations WHERE id=$1")
            .bind(res_id)
            .fetch_optional(&state.pool)
            .await?;
    let wh_id = wh_id.ok_or_else(|| AppError::NotFound("Reservation not found.".into()))?;
    let scope = require_wh_perm(&state, &user, wh_id, "inventory.manage").await?;

    let mut tx = state.pool.begin().await?;
    let (status, loc_id, prod_id, var_id, qty): (String, Uuid, Uuid, Uuid, Decimal) = sqlx::query_as(
        "SELECT status, location_id, product_id, variant_id, qty FROM mise_stock_reservations WHERE id=$1 FOR UPDATE",
    ).bind(res_id).fetch_one(&mut *tx).await?;
    if status == "released" {
        tx.commit().await?;
        return Ok(Json(fetch_reservation_dto(&state, res_id).await?));
    }
    if status != "active" {
        return Err(AppError::Conflict(
            "Only active reservations can be released.".into(),
        ));
    }
    let loc = load_location_ctx_tx(&mut tx, loc_id).await?;
    let bal = lock_or_create_balance_tx(&mut tx, &loc, prod_id, var_id).await?;
    let new_res = q4(bal.reserved_qty - qty);
    let now = Utc::now();
    sqlx::query("UPDATE mise_stock_balances SET reserved_qty=$1, updated_at=$2 WHERE id=$3")
        .bind(if new_res > ZERO { new_res } else { ZERO })
        .bind(now)
        .bind(bal.id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE mise_stock_reservations SET status='released', released_at=$1, released_by_id=$2, updated_at=$1 WHERE id=$3")
        .bind(now).bind(user.id).bind(res_id).execute(&mut *tx).await?;
    record_audit_event_tx(
        &mut tx,
        "inventory.reservation_released",
        "stock_reservation",
        &res_id.to_string(),
        Some(user.id),
        &user.email,
        Some(scope.organization_id),
        Some(scope.company_id),
        Some(scope.branch_id),
        json!({"qty": fmt4(qty)}),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(fetch_reservation_dto(&state, res_id).await?))
}

// ---------- Transfers ----------

#[derive(sqlx::FromRow)]
struct TransferDtoRow {
    id: Uuid,
    company_id: Uuid,
    number: String,
    source_warehouse_id: Uuid,
    source_warehouse_name: String,
    source_location_id: Uuid,
    source_location_code: String,
    dest_warehouse_id: Uuid,
    dest_warehouse_name: String,
    dest_location_id: Uuid,
    dest_location_code: String,
    transit_location_id: Option<Uuid>,
    use_in_transit: bool,
    status: String,
    notes: String,
    dispatched_at: Option<DateTime<Utc>>,
    received_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
}

async fn fetch_transfer_dto(state: &AppState, id: Uuid, include_cost: bool) -> AppResult<Value> {
    let r: TransferDtoRow = sqlx::query_as(
        "SELECT t.id, t.company_id, t.number, t.source_warehouse_id, sw.name AS source_warehouse_name,
                t.source_location_id, sl.code AS source_location_code,
                t.dest_warehouse_id, dw.name AS dest_warehouse_name, t.dest_location_id, dl.code AS dest_location_code,
                t.transit_location_id, t.use_in_transit, t.status, t.notes, t.dispatched_at, t.received_at, t.created_at
         FROM mise_stock_transfers t
         JOIN mise_warehouses sw ON sw.id = t.source_warehouse_id JOIN mise_stock_locations sl ON sl.id = t.source_location_id
         JOIN mise_warehouses dw ON dw.id = t.dest_warehouse_id JOIN mise_stock_locations dl ON dl.id = t.dest_location_id
         WHERE t.id=$1",
    ).bind(id).fetch_one(&state.pool).await?;
    type TransferLineRow = (
        Uuid,
        Uuid,
        String,
        Uuid,
        String,
        String,
        Decimal,
        Decimal,
        Decimal,
    );
    let line_rows: Vec<TransferLineRow> = sqlx::query_as(
        "SELECT l.id, l.product_id, p.name, l.variant_id, v.sku, v.name, l.qty, l.unit_cost, l.total_cost
         FROM mise_stock_transfer_lines l JOIN mise_products p ON p.id = l.product_id JOIN mise_product_variants v ON v.id = l.variant_id
         WHERE l.transfer_id=$1 ORDER BY l.id",
    ).bind(id).fetch_all(&state.pool).await?;
    let lines: Vec<Value> = line_rows.into_iter().map(|l| {
        let mut lo = json!({
            "id": l.0, "product": l.1, "product_name": l.2, "variant": l.3, "variant_sku": l.4,
            "variant_name": l.5, "qty": fmt4(l.6), "unit_cost": fmt4(l.7), "total_cost": fmt4(l.8),
        });
        if !include_cost { strip_keys(&mut lo, &["unit_cost", "total_cost"]); }
        lo
    }).collect();
    Ok(json!({
        "id": r.id, "company": r.company_id, "number": r.number, "source_warehouse": r.source_warehouse_id, "source_warehouse_name": r.source_warehouse_name,
        "source_location": r.source_location_id, "source_location_code": r.source_location_code, "dest_warehouse": r.dest_warehouse_id, "dest_warehouse_name": r.dest_warehouse_name,
        "dest_location": r.dest_location_id, "dest_location_code": r.dest_location_code, "transit_location": r.transit_location_id, "use_in_transit": r.use_in_transit,
        "status": r.status, "notes": r.notes, "dispatched_at": r.dispatched_at, "received_at": r.received_at, "lines": lines, "created_at": r.created_at,
    }))
}

pub async fn transfers_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<InvQuery>,
) -> AppResult<Json<Vec<Value>>> {
    let user = state.require_user(&headers).await?;
    let whs = scoped_warehouses(
        &state,
        &user,
        "inventory.view",
        q.branch_id.as_deref(),
        None,
    )
    .await?;
    if whs.is_empty() {
        return Ok(Json(vec![]));
    }
    let include_cost = can_view_cost_wh(&state, user.id, &whs).await?;
    let wh_ids: Vec<Uuid> = whs.into_iter().map(|w| w.id).collect();
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT DISTINCT id FROM mise_stock_transfers WHERE source_warehouse_id = ANY($1) OR dest_warehouse_id = ANY($1) ORDER BY id",
    ).bind(&wh_ids).fetch_all(&state.pool).await?;
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        out.push(fetch_transfer_dto(&state, id, include_cost).await?);
    }
    Ok(Json(out))
}

pub async fn transfers_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let src_wh_id = parse_uuid_param(
        body.get("source_warehouse")
            .and_then(|v| v.as_str())
            .unwrap_or(""),
        "source_warehouse",
    )?;
    let dst_wh_id = parse_uuid_param(
        body.get("dest_warehouse")
            .and_then(|v| v.as_str())
            .unwrap_or(""),
        "dest_warehouse",
    )?;
    let src_scope = require_wh_perm(&state, &user, src_wh_id, "inventory.manage").await?;
    let dst_scope = require_wh_perm(&state, &user, dst_wh_id, "inventory.manage").await?;
    if src_scope.company_id != dst_scope.company_id {
        return Err(AppError::BadRequest(
            "Source and destination warehouses must belong to the same company.".into(),
        ));
    }
    let lines = body
        .get("lines")
        .and_then(|v| v.as_array())
        .filter(|a| !a.is_empty())
        .ok_or_else(|| AppError::field_error("lines", "At least one transfer line is required."))?;

    let mut tx = state.pool.begin().await?;
    let src_loc = if let Some(s) = body
        .get("source_location")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        parse_uuid_param(s, "source_location")?
    } else {
        get_default_location_tx(&mut tx, src_wh_id, "main").await?
    };
    let dst_loc = if let Some(s) = body
        .get("dest_location")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        parse_uuid_param(s, "dest_location")?
    } else {
        get_default_location_tx(&mut tx, dst_wh_id, "main").await?
    };

    let trf_id = Uuid::new_v4();
    let now = Utc::now();
    let number = body
        .get("number")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| gen_doc_number("TRF"));
    let use_transit = body
        .get("use_in_transit")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let notes = body.get("notes").and_then(|v| v.as_str()).unwrap_or("");
    sqlx::query(
        "INSERT INTO mise_stock_transfers
         (id, created_at, updated_at, organization_id, company_id, number, source_warehouse_id, source_location_id,
          dest_warehouse_id, dest_location_id, transit_location_id, use_in_transit, status, idempotency_key, notes, dispatched_at, received_at, created_by_id, posted_by_id)
         VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,NULL,$10,'draft','',$11,NULL,NULL,$12,NULL)",
    ).bind(trf_id).bind(now).bind(src_scope.organization_id).bind(src_scope.company_id).bind(&number)
     .bind(src_wh_id).bind(src_loc).bind(dst_wh_id).bind(dst_loc).bind(use_transit).bind(notes).bind(user.id)
     .execute(&mut *tx).await?;

    for item in lines {
        let vid = parse_uuid_param(
            item.get("variant").and_then(|v| v.as_str()).unwrap_or(""),
            "variant",
        )?;
        let qty = q4(
            parse_decimal_field(item.get("qty").unwrap_or(&Value::Null), "qty")
                .map_err(AppError::BadRequest)?,
        );
        let (pid, _, _, _) = validate_variant_tx(&mut tx, vid, src_scope.company_id).await?;
        sqlx::query(
            "INSERT INTO mise_stock_transfer_lines (id, created_at, updated_at, transfer_id, product_id, variant_id, qty, unit_cost, total_cost)
             VALUES ($1,$2,$2,$3,$4,$5,$6,0,0)",
        ).bind(Uuid::new_v4()).bind(now).bind(trf_id).bind(pid).bind(vid).bind(qty).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    let include_cost = can_view_cost_wh(&state, user.id, &[src_scope, dst_scope]).await?;
    Ok((
        StatusCode::CREATED,
        Json(fetch_transfer_dto(&state, trf_id, include_cost).await?),
    ))
}

pub async fn transfer_post(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Option<Json<Value>>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let trf_id = parse_uuid_param(&id, "id")?;
    let idem = body
        .as_ref()
        .and_then(|b| b.get("idempotency_key"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let wh_pair: Option<(Uuid, Uuid)> = sqlx::query_as(
        "SELECT source_warehouse_id, dest_warehouse_id FROM mise_stock_transfers WHERE id=$1",
    )
    .bind(trf_id)
    .fetch_optional(&state.pool)
    .await?;
    let (src_wh_id, dst_wh_id) =
        wh_pair.ok_or_else(|| AppError::NotFound("Transfer not found.".into()))?;
    let src_scope = require_wh_perm(&state, &user, src_wh_id, "inventory.manage").await?;
    let dst_scope = assert_warehouse_access(&state.pool, &user, dst_wh_id).await?;

    let mut tx = state.pool.begin().await?;
    #[allow(clippy::type_complexity)]
    let (org_id, number, src_loc_id, dst_loc_id, mut transit_loc_id, use_transit, status, cur_idem): (Uuid, String, Uuid, Uuid, Option<Uuid>, bool, String, String) = sqlx::query_as(
        "SELECT organization_id, number, source_location_id, dest_location_id, transit_location_id, use_in_transit, status, idempotency_key
         FROM mise_stock_transfers WHERE id=$1 FOR UPDATE",
    ).bind(trf_id).fetch_one(&mut *tx).await?;

    if !idem.is_empty() {
        let holder: Option<String> = sqlx::query_scalar(
            "SELECT number FROM mise_stock_transfers WHERE organization_id=$1 AND idempotency_key=$2 AND id <> $3 LIMIT 1",
        ).bind(org_id).bind(&idem).bind(trf_id).fetch_optional(&mut *tx).await?;
        if let Some(h) = holder {
            return Err(AppError::Conflict(format!(
                "Idempotency key '{idem}' was already used by transfer {h}."
            )));
        }
    }
    if !idem.is_empty() && cur_idem == idem && (status == "posted" || status == "in_transit") {
        tx.commit().await?;
        let include_cost = can_view_cost_wh(&state, user.id, &[src_scope, dst_scope]).await?;
        return Ok(Json(
            fetch_transfer_dto(&state, trf_id, include_cost).await?,
        ));
    }
    if status != "draft" {
        return Err(AppError::Conflict(format!(
            "Transfer {number} is already {status} and cannot be posted again."
        )));
    }
    if src_loc_id == dst_loc_id {
        return Err(AppError::BadRequest(
            "Source and destination locations must be different.".into(),
        ));
    }
    let lines: Vec<(Uuid, Uuid, Uuid, String, Decimal)> = sqlx::query_as(
        "SELECT l.id, l.product_id, l.variant_id, v.sku, l.qty FROM mise_stock_transfer_lines l JOIN mise_product_variants v ON v.id = l.variant_id WHERE l.transfer_id=$1 ORDER BY l.id",
    ).bind(trf_id).fetch_all(&mut *tx).await?;
    if lines.is_empty() {
        return Err(AppError::BadRequest(
            "Transfer must contain at least one line.".into(),
        ));
    }

    let target_loc_id = if use_transit {
        let tl = match transit_loc_id {
            Some(id) => id,
            None => get_default_location_tx(&mut tx, dst_wh_id, "in_transit").await?,
        };
        transit_loc_id = Some(tl);
        tl
    } else {
        dst_loc_id
    };
    let src_loc = load_location_ctx_tx(&mut tx, src_loc_id).await?;
    let tgt_loc = load_location_ctx_tx(&mut tx, target_loc_id).await?;
    let now = Utc::now();

    for (line_id, prod_id, var_id, sku, qty) in &lines {
        let (_, uc, tc, slices) = issue_stock_fifo_tx(
            &mut tx,
            &src_loc,
            *prod_id,
            *var_id,
            sku,
            *qty,
            "transfer_out",
            "stock_transfer",
            &trf_id.to_string(),
            &number,
            &format!("trf:{trf_id}:{line_id}:out"),
            false,
            true,
            Some(now),
            &format!("Transfer {number} out"),
            Some(user.id),
        )
        .await?;
        for (idx, s) in slices.iter().enumerate() {
            let line_id_str = line_id.to_string();
            receive_stock_with_source_tx(
                &mut tx,
                &tgt_loc,
                *prod_id,
                *var_id,
                s.qty,
                s.unit_cost,
                "transfer_in",
                &s.batch_number,
                s.expiry_date,
                Some(s.received_at),
                s.supplier_id,
                "stock_transfer",
                &trf_id.to_string(),
                &line_id_str,
                &number,
                &format!("trf:{trf_id}:{line_id}:in:{idx}"),
                &format!("Transfer {number} in"),
                Some(user.id),
            )
            .await?;
        }
        sqlx::query("UPDATE mise_stock_transfer_lines SET unit_cost=$1, total_cost=$2, updated_at=$3 WHERE id=$4")
            .bind(uc).bind(tc).bind(now).bind(line_id).execute(&mut *tx).await?;
    }

    let (new_status, rec_at) = if use_transit {
        ("in_transit", None)
    } else {
        ("posted", Some(now))
    };
    let final_idem = if !idem.is_empty() && cur_idem.is_empty() {
        idem
    } else {
        cur_idem
    };
    sqlx::query("UPDATE mise_stock_transfers SET transit_location_id=$1, status=$2, dispatched_at=$3, received_at=$4, posted_by_id=$5, idempotency_key=$6, updated_at=$3 WHERE id=$7")
        .bind(transit_loc_id).bind(new_status).bind(now).bind(rec_at).bind(user.id).bind(&final_idem).bind(trf_id)
        .execute(&mut *tx).await?;
    record_audit_event_tx(
        &mut tx,
        "inventory.transfer_posted",
        "stock_transfer",
        &trf_id.to_string(),
        Some(user.id),
        &user.email,
        Some(src_scope.organization_id),
        Some(src_scope.company_id),
        Some(src_scope.branch_id),
        json!({"number": number, "status": new_status, "lines": lines.len()}),
    )
    .await?;
    tx.commit().await?;
    let include_cost = can_view_cost_wh(&state, user.id, &[src_scope, dst_scope]).await?;
    Ok(Json(
        fetch_transfer_dto(&state, trf_id, include_cost).await?,
    ))
}

pub async fn transfer_receive(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Option<Json<Value>>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let trf_id = parse_uuid_param(&id, "id")?;
    let idem = body
        .as_ref()
        .and_then(|b| b.get("idempotency_key"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let wh_pair: Option<(Uuid, Uuid)> = sqlx::query_as(
        "SELECT source_warehouse_id, dest_warehouse_id FROM mise_stock_transfers WHERE id=$1",
    )
    .bind(trf_id)
    .fetch_optional(&state.pool)
    .await?;
    let (src_wh_id, dst_wh_id) =
        wh_pair.ok_or_else(|| AppError::NotFound("Transfer not found.".into()))?;
    let dst_scope = require_wh_perm(&state, &user, dst_wh_id, "inventory.manage").await?;
    let src_scope = assert_warehouse_access(&state.pool, &user, src_wh_id).await?;

    let mut tx = state.pool.begin().await?;
    let (number, transit_loc_id, dst_loc_id, status): (String, Option<Uuid>, Uuid, String) = sqlx::query_as(
        "SELECT number, transit_location_id, dest_location_id, status FROM mise_stock_transfers WHERE id=$1 FOR UPDATE",
    ).bind(trf_id).fetch_one(&mut *tx).await?;
    if status == "posted" && !idem.is_empty() {
        let matched: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM mise_audit_logs
             WHERE action='inventory.transfer_received' AND resource_id=$1
               AND metadata->>'idempotency_key' = $2 LIMIT 1",
        )
        .bind(trf_id.to_string())
        .bind(&idem)
        .fetch_optional(&mut *tx)
        .await?;
        if matched.is_some() {
            tx.commit().await?;
            let include_cost = can_view_cost_wh(&state, user.id, &[src_scope, dst_scope]).await?;
            return Ok(Json(
                fetch_transfer_dto(&state, trf_id, include_cost).await?,
            ));
        }
    }
    if status != "in_transit" {
        return Err(AppError::Conflict(
            "Only IN_TRANSIT transfers can be received.".into(),
        ));
    }
    let tl =
        transit_loc_id.ok_or_else(|| AppError::Conflict("Transit location missing.".into()))?;
    let transit_loc = load_location_ctx_tx(&mut tx, tl).await?;
    let dst_loc = load_location_ctx_tx(&mut tx, dst_loc_id).await?;
    let lines: Vec<(Uuid, Uuid, Uuid, String, Decimal)> = sqlx::query_as(
        "SELECT l.id, l.product_id, l.variant_id, v.sku, l.qty FROM mise_stock_transfer_lines l JOIN mise_product_variants v ON v.id = l.variant_id WHERE l.transfer_id=$1 ORDER BY l.variant_id, l.id",
    ).bind(trf_id).fetch_all(&mut *tx).await?;
    let now = Utc::now();
    for (line_id, prod_id, var_id, sku, qty) in &lines {
        let (_, _, _, slices) = issue_transit_batches_tx(
            &mut tx,
            &transit_loc,
            trf_id,
            &number,
            *line_id,
            *prod_id,
            *var_id,
            sku,
            *qty,
            Some(now),
            Some(user.id),
        )
        .await?;
        let line_id_str = line_id.to_string();
        for (idx, s) in slices.iter().enumerate() {
            receive_stock_with_source_tx(
                &mut tx,
                &dst_loc,
                *prod_id,
                *var_id,
                s.qty,
                s.unit_cost,
                "transfer_in",
                &s.batch_number,
                s.expiry_date,
                Some(s.received_at),
                s.supplier_id,
                "stock_transfer_receive",
                &trf_id.to_string(),
                &line_id_str,
                &number,
                &format!("trf:{trf_id}:{line_id}:dest_in:{idx}"),
                &format!("Transfer {number} received (line {line_id_str})"),
                Some(user.id),
            )
            .await?;
        }
    }
    sqlx::query("UPDATE mise_stock_transfers SET status='posted', received_at=$1, updated_at=$1 WHERE id=$2").bind(now).bind(trf_id).execute(&mut *tx).await?;
    record_audit_event_tx(
        &mut tx,
        "inventory.transfer_received",
        "stock_transfer",
        &trf_id.to_string(),
        Some(user.id),
        &user.email,
        Some(dst_scope.organization_id),
        Some(dst_scope.company_id),
        Some(dst_scope.branch_id),
        if idem.is_empty() {
            json!({"number": number, "lines": lines.len()})
        } else {
            json!({"number": number, "lines": lines.len(), "idempotency_key": idem})
        },
    )
    .await?;
    tx.commit().await?;
    let include_cost = can_view_cost_wh(&state, user.id, &[src_scope, dst_scope]).await?;
    Ok(Json(
        fetch_transfer_dto(&state, trf_id, include_cost).await?,
    ))
}

// ---------- Adjustments ----------

async fn fetch_adjustment_dto(state: &AppState, id: Uuid, include_cost: bool) -> AppResult<Value> {
    #[allow(clippy::type_complexity)]
    let r: (Uuid, Uuid, Uuid, String, Uuid, String, String, String, String, Option<Uuid>, String, Decimal, Option<DateTime<Utc>>, DateTime<Utc>) = sqlx::query_as(
        "SELECT a.id, a.company_id, a.branch_id, w.name, a.warehouse_id, l.code, a.number, a.reason, a.status,
                a.reversal_of_id, a.notes, a.total_cost, a.posted_at, a.created_at
         FROM mise_stock_adjustments a
         JOIN mise_warehouses w ON w.id = a.warehouse_id JOIN mise_stock_locations l ON l.id = a.location_id
         WHERE a.id=$1",
    ).bind(id).fetch_one(&state.pool).await?;
    let loc_id: Uuid =
        sqlx::query_scalar("SELECT location_id FROM mise_stock_adjustments WHERE id=$1")
            .bind(id)
            .fetch_one(&state.pool)
            .await?;
    type AdjLineDtoRow = (
        Uuid,
        Uuid,
        String,
        Uuid,
        String,
        Decimal,
        Decimal,
        Decimal,
        String,
        Option<NaiveDate>,
    );
    let line_rows: Vec<AdjLineDtoRow> = sqlx::query_as(
        "SELECT l.id, l.product_id, p.name, l.variant_id, v.sku, l.qty, l.unit_cost, l.total_cost, l.batch_number, l.expiry_date
         FROM mise_stock_adjustment_lines l JOIN mise_products p ON p.id = l.product_id JOIN mise_product_variants v ON v.id = l.variant_id
         WHERE l.adjustment_id=$1 ORDER BY l.id",
    ).bind(id).fetch_all(&state.pool).await?;
    let lines: Vec<Value> = line_rows
        .into_iter()
        .map(|l| {
            let mut lo = json!({
                "id": l.0, "product": l.1, "product_name": l.2, "variant": l.3, "variant_sku": l.4,
                "qty": fmt4(l.5), "unit_cost": fmt4(l.6), "total_cost": fmt4(l.7),
                "batch_number": l.8, "expiry_date": l.9,
            });
            if !include_cost {
                strip_keys(&mut lo, &["unit_cost", "total_cost"]);
            }
            lo
        })
        .collect();
    let mut obj = json!({
        "id": r.0, "company": r.1, "branch": r.2, "warehouse": r.4, "warehouse_name": r.3,
        "location": loc_id, "location_code": r.5, "number": r.6, "reason": r.7, "status": r.8,
        "reversal_of": r.9, "notes": r.10, "total_cost": fmt4(r.11), "posted_at": r.12, "lines": lines, "created_at": r.13,
    });
    if !include_cost {
        strip_keys(&mut obj, &["total_cost"]);
    }
    Ok(obj)
}

pub async fn adjustments_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<InvQuery>,
) -> AppResult<Json<Vec<Value>>> {
    let user = state.require_user(&headers).await?;
    let whs = scoped_warehouses(
        &state,
        &user,
        "inventory.view",
        q.branch_id.as_deref(),
        q.warehouse_id.as_deref(),
    )
    .await?;
    if whs.is_empty() {
        return Ok(Json(vec![]));
    }
    let include_cost = can_view_cost_wh(&state, user.id, &whs).await?;
    let wh_ids: Vec<Uuid> = whs.into_iter().map(|w| w.id).collect();
    let ids: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM mise_stock_adjustments WHERE warehouse_id = ANY($1) ORDER BY created_at DESC").bind(&wh_ids).fetch_all(&state.pool).await?;
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        out.push(fetch_adjustment_dto(&state, id, include_cost).await?);
    }
    Ok(Json(out))
}

pub async fn adjustments_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let wh_id = parse_uuid_param(
        body.get("warehouse").and_then(|v| v.as_str()).unwrap_or(""),
        "warehouse",
    )?;
    let scope = require_wh_perm(&state, &user, wh_id, "inventory.manage").await?;
    let lines = body
        .get("lines")
        .and_then(|v| v.as_array())
        .filter(|a| !a.is_empty())
        .ok_or_else(|| {
            AppError::field_error("lines", "At least one adjustment line is required.")
        })?;
    let mut tx = state.pool.begin().await?;
    let loc_id = if let Some(s) = body
        .get("location")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        parse_uuid_param(s, "location")?
    } else {
        get_default_location_tx(&mut tx, wh_id, "main").await?
    };
    let rev_of = match body
        .get("reversal_of")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        Some(s) => Some(parse_uuid_param(s, "reversal_of")?),
        None => None,
    };
    let adj_id = Uuid::new_v4();
    let now = Utc::now();
    let number = body
        .get("number")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| gen_doc_number("ADJ"));
    let reason = body
        .get("reason")
        .and_then(|v| v.as_str())
        .unwrap_or("write_off");
    let notes = body.get("notes").and_then(|v| v.as_str()).unwrap_or("");
    sqlx::query(
        "INSERT INTO mise_stock_adjustments
         (id, created_at, updated_at, organization_id, company_id, branch_id, warehouse_id, location_id, number, reason, status, idempotency_key, reversal_of_id, notes, total_cost, posted_at, created_by_id, posted_by_id)
         VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,'draft','',$10,$11,0,NULL,$12,NULL)",
    ).bind(adj_id).bind(now).bind(scope.organization_id).bind(scope.company_id).bind(scope.branch_id)
     .bind(wh_id).bind(loc_id).bind(&number).bind(reason).bind(rev_of).bind(notes).bind(user.id).execute(&mut *tx).await?;
    for item in lines {
        let vid = parse_uuid_param(
            item.get("variant").and_then(|v| v.as_str()).unwrap_or(""),
            "variant",
        )?;
        let qty = q4(
            parse_decimal_field(item.get("qty").unwrap_or(&Value::Null), "qty")
                .map_err(AppError::BadRequest)?,
        );
        let ucost = match item.get("unit_cost") {
            Some(v) => q4(parse_decimal_field(v, "unit_cost").map_err(AppError::BadRequest)?),
            None => ZERO,
        };
        let bnum = item
            .get("batch_number")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let exp =
            match item
                .get("expiry_date")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
            {
                Some(s) => Some(NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|_| {
                    AppError::field_error("expiry_date", "Date must be YYYY-MM-DD.")
                })?),
                None => None,
            };
        let (pid, _, _, _) = validate_variant_tx(&mut tx, vid, scope.company_id).await?;
        sqlx::query(
            "INSERT INTO mise_stock_adjustment_lines (id, created_at, updated_at, adjustment_id, product_id, variant_id, qty, unit_cost, total_cost, batch_number, expiry_date)
             VALUES ($1,$2,$2,$3,$4,$5,$6,$7,0,$8,$9)",
        ).bind(Uuid::new_v4()).bind(now).bind(adj_id).bind(pid).bind(vid).bind(qty).bind(ucost).bind(bnum).bind(exp).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    let include_cost = user_has_permission(
        &state.pool,
        user.id,
        "finance.view_cost",
        Some(scope.organization_id),
        Some(scope.branch_id),
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(fetch_adjustment_dto(&state, adj_id, include_cost).await?),
    ))
}

pub async fn adjustment_post(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Option<Json<Value>>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let adj_id = parse_uuid_param(&id, "id")?;
    let idem = body
        .as_ref()
        .and_then(|b| b.get("idempotency_key"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let wh_id: Option<Uuid> =
        sqlx::query_scalar("SELECT warehouse_id FROM mise_stock_adjustments WHERE id=$1")
            .bind(adj_id)
            .fetch_optional(&state.pool)
            .await?;
    let wh_id = wh_id.ok_or_else(|| AppError::NotFound("Adjustment not found.".into()))?;
    let scope = require_wh_perm(&state, &user, wh_id, "inventory.manage").await?;

    let mut tx = state.pool.begin().await?;
    #[allow(clippy::type_complexity)]
    let (org_id, loc_id, number, reason, status, notes, cur_idem): (Uuid, Uuid, String, String, String, String, String) = sqlx::query_as(
        "SELECT organization_id, location_id, number, reason, status, notes, idempotency_key FROM mise_stock_adjustments WHERE id=$1 FOR UPDATE",
    ).bind(adj_id).fetch_one(&mut *tx).await?;
    if !idem.is_empty() {
        let holder: Option<String> = sqlx::query_scalar("SELECT number FROM mise_stock_adjustments WHERE organization_id=$1 AND idempotency_key=$2 AND id <> $3 LIMIT 1")
            .bind(org_id).bind(&idem).bind(adj_id).fetch_optional(&mut *tx).await?;
        if let Some(h) = holder {
            return Err(AppError::Conflict(format!(
                "Idempotency key '{idem}' was already used by adjustment {h}."
            )));
        }
    }
    if !idem.is_empty() && cur_idem == idem && status == "posted" {
        tx.commit().await?;
        let include_cost = user_has_permission(
            &state.pool,
            user.id,
            "finance.view_cost",
            Some(scope.organization_id),
            Some(scope.branch_id),
        )
        .await?;
        return Ok(Json(
            fetch_adjustment_dto(&state, adj_id, include_cost).await?,
        ));
    }
    if status != "draft" {
        return Err(AppError::Conflict(format!(
            "Adjustment {number} is already {status}."
        )));
    }
    let loc = load_location_ctx_tx(&mut tx, loc_id).await?;
    type AdjPostLineRow = (
        Uuid,
        Uuid,
        Uuid,
        String,
        Decimal,
        Decimal,
        Decimal,
        String,
        Option<NaiveDate>,
    );
    let lines: Vec<AdjPostLineRow> = sqlx::query_as(
        "SELECT l.id, l.product_id, l.variant_id, v.sku, l.qty, l.unit_cost, COALESCE(v.purchase_price, p.purchase_price), l.batch_number, l.expiry_date
         FROM mise_stock_adjustment_lines l JOIN mise_product_variants v ON v.id = l.variant_id JOIN mise_products p ON p.id = l.product_id
         WHERE l.adjustment_id=$1 ORDER BY l.id",
    ).bind(adj_id).fetch_all(&mut *tx).await?;
    if lines.is_empty() {
        return Err(AppError::BadRequest(
            "Adjustment must contain at least one line.".into(),
        ));
    }

    let now = Utc::now();
    let mut total_cost = ZERO;
    let note_str = if notes.is_empty() {
        reason.as_str()
    } else {
        notes.as_str()
    };
    for (lid, prod_id, var_id, sku, qty, ucost, eff_cost, bnum, exp) in &lines {
        let (line_uc, line_tc) = if reason == "correction_in" || reason == "opening_balance" {
            let c = if *ucost > ZERO { *ucost } else { *eff_cost };
            let lot = if bnum.is_empty() {
                gen_batch_number("ADJ")
            } else {
                bnum.clone()
            };
            let (_, _, uc, tc) = receive_stock_tx(
                &mut tx,
                &loc,
                *prod_id,
                *var_id,
                *qty,
                c,
                "adjustment_in",
                &lot,
                *exp,
                Some(now),
                None,
                "stock_adjustment",
                &adj_id.to_string(),
                &number,
                &format!("adj:{adj_id}:{lid}:in"),
                note_str,
                Some(user.id),
            )
            .await?;
            (uc, tc)
        } else if matches!(
            reason.as_str(),
            "quarantine" | "damage" | "quarantine_release"
        ) {
            let (tgt_type, out_mt, in_mt) = match reason.as_str() {
                "quarantine" => ("quarantine", "transfer_out", "quarantine_in"),
                "damage" => ("damaged", "damage_out", "transfer_in"),
                _ => ("main", "quarantine_out", "transfer_in"),
            };
            let tgt_id = get_default_location_tx(&mut tx, wh_id, tgt_type).await?;
            let tgt_loc = load_location_ctx_tx(&mut tx, tgt_id).await?;
            let (_, uc, tc, slices) = issue_stock_fifo_tx(
                &mut tx,
                &loc,
                *prod_id,
                *var_id,
                sku,
                *qty,
                out_mt,
                "stock_adjustment",
                &adj_id.to_string(),
                &number,
                &format!("adj:{adj_id}:{lid}:q_out"),
                false,
                true,
                Some(now),
                note_str,
                Some(user.id),
            )
            .await?;
            for (idx, s) in slices.iter().enumerate() {
                receive_stock_tx(
                    &mut tx,
                    &tgt_loc,
                    *prod_id,
                    *var_id,
                    s.qty,
                    s.unit_cost,
                    in_mt,
                    &s.batch_number,
                    s.expiry_date,
                    Some(s.received_at),
                    s.supplier_id,
                    "stock_adjustment",
                    &adj_id.to_string(),
                    &number,
                    &format!("adj:{adj_id}:{lid}:q_in:{idx}"),
                    "",
                    Some(user.id),
                )
                .await?;
            }
            (uc, tc)
        } else {
            let (_, uc, tc, _) = issue_stock_fifo_tx(
                &mut tx,
                &loc,
                *prod_id,
                *var_id,
                sku,
                *qty,
                "adjustment_out",
                "stock_adjustment",
                &adj_id.to_string(),
                &number,
                &format!("adj:{adj_id}:{lid}:out"),
                false,
                true,
                Some(now),
                note_str,
                Some(user.id),
            )
            .await?;
            (uc, tc)
        };
        sqlx::query("UPDATE mise_stock_adjustment_lines SET unit_cost=$1, total_cost=$2, updated_at=$3 WHERE id=$4")
            .bind(line_uc).bind(line_tc).bind(now).bind(lid).execute(&mut *tx).await?;
        total_cost = q4(total_cost + line_tc);
    }
    let final_idem = if !idem.is_empty() && cur_idem.is_empty() {
        idem
    } else {
        cur_idem
    };
    sqlx::query("UPDATE mise_stock_adjustments SET status='posted', total_cost=$1, posted_at=$2, posted_by_id=$3, idempotency_key=$4, updated_at=$2 WHERE id=$5")
        .bind(total_cost).bind(now).bind(user.id).bind(&final_idem).bind(adj_id).execute(&mut *tx).await?;
    record_audit_event_tx(
        &mut tx,
        "inventory.adjustment_posted",
        "stock_adjustment",
        &adj_id.to_string(),
        Some(user.id),
        &user.email,
        Some(scope.organization_id),
        Some(scope.company_id),
        Some(scope.branch_id),
        json!({"number": number, "reason": reason, "lines": lines.len()}),
    )
    .await?;
    tx.commit().await?;
    let include_cost = user_has_permission(
        &state.pool,
        user.id,
        "finance.view_cost",
        Some(scope.organization_id),
        Some(scope.branch_id),
    )
    .await?;
    Ok(Json(
        fetch_adjustment_dto(&state, adj_id, include_cost).await?,
    ))
}

// ---------- Inventory Counts ----------

async fn fetch_count_dto(state: &AppState, id: Uuid, include_cost: bool) -> AppResult<Value> {
    #[allow(clippy::type_complexity)]
    let r: (Uuid, Uuid, Uuid, Uuid, String, Uuid, String, String, String, String, DateTime<Utc>, Option<Uuid>, Option<Uuid>, Option<DateTime<Utc>>, DateTime<Utc>) = sqlx::query_as(
        "SELECT c.id, c.company_id, c.branch_id, c.warehouse_id, w.name, c.location_id, l.code, c.number, c.status, c.notes, c.counted_at, c.created_by_id, c.snapshot_id, c.posted_at, c.created_at
         FROM mise_inventory_counts c JOIN mise_warehouses w ON w.id = c.warehouse_id JOIN mise_stock_locations l ON l.id = c.location_id
         WHERE c.id=$1",
    ).bind(id).fetch_one(&state.pool).await?;
    #[allow(clippy::type_complexity)]
    let line_rows: Vec<(Uuid, Uuid, String, Uuid, String, Decimal, Decimal, Decimal, Decimal, Decimal, i64, String)> = sqlx::query_as(
        "SELECT l.id, l.product_id, p.name, l.variant_id, v.sku, l.system_qty, l.counted_qty, l.variance_qty, l.unit_cost, l.total_cost_impact, l.baseline_movement_version, l.notes
         FROM mise_inventory_count_lines l JOIN mise_products p ON p.id = l.product_id JOIN mise_product_variants v ON v.id = l.variant_id
         WHERE l.inventory_count_id=$1 ORDER BY l.id",
    ).bind(id).fetch_all(&state.pool).await?;
    let lines: Vec<Value> = line_rows
        .into_iter()
        .map(|l| {
            let mut lo = json!({
                "id": l.0, "product": l.1, "product_name": l.2, "variant": l.3, "variant_sku": l.4,
                "system_qty": fmt4(l.5), "counted_qty": fmt4(l.6), "variance_qty": fmt4(l.7),
                "unit_cost": fmt4(l.8), "total_cost_impact": fmt4(l.9),
                "baseline_movement_version": l.10, "notes": l.11,
            });
            if !include_cost {
                strip_keys(&mut lo, &["unit_cost", "total_cost_impact"]);
            }
            lo
        })
        .collect();
    Ok(json!({
        "id": r.0, "company": r.1, "branch": r.2, "warehouse": r.3, "warehouse_name": r.4,
        "location": r.5, "location_code": r.6, "number": r.7, "status": r.8,
        "notes": r.9, "counted_at": r.10, "created_by": r.11, "snapshot_id": r.12,
        "posted_at": r.13, "lines": lines, "created_at": r.14,
    }))
}

async fn fetch_snapshot_dto(state: &AppState, snapshot_id: Uuid) -> AppResult<Value> {
    #[allow(clippy::type_complexity)]
    let r: Option<(Uuid, Uuid, Uuid, Uuid, String, Uuid, String, DateTime<Utc>, Uuid, String, Option<Uuid>, String)> = sqlx::query_as(
        "SELECT s.id, s.company_id, s.branch_id, s.warehouse_id, w.name, s.location_id, l.code, s.captured_at, s.captured_by_id, s.status, s.consumed_by_count_id, s.notes
         FROM mise_inventory_count_snapshots s
         JOIN mise_warehouses w ON w.id = s.warehouse_id
         JOIN mise_stock_locations l ON l.id = s.location_id
         WHERE s.id = $1",
    )
    .bind(snapshot_id)
    .fetch_optional(&state.pool)
    .await?;
    let r = r.ok_or_else(|| AppError::NotFound("Inventory count snapshot not found.".into()))?;
    let line_rows: Vec<(Uuid, Uuid, String, Decimal, i64)> = sqlx::query_as(
        "SELECT sl.product_id, sl.variant_id, v.sku, sl.system_qty, sl.movement_version
         FROM mise_inventory_count_snapshot_lines sl
         JOIN mise_product_variants v ON v.id = sl.variant_id
         WHERE sl.snapshot_id = $1
         ORDER BY v.sku, sl.variant_id",
    )
    .bind(snapshot_id)
    .fetch_all(&state.pool)
    .await?;
    let lines: Vec<Value> = line_rows
        .into_iter()
        .map(|l| {
            json!({
                "product": l.0,
                "variant": l.1,
                "variant_sku": l.2,
                "system_qty": fmt4(l.3),
                "movement_version": l.4,
            })
        })
        .collect();
    Ok(json!({
        "id": r.0,
        "company": r.1,
        "branch": r.2,
        "warehouse": r.3,
        "warehouse_name": r.4,
        "location": r.5,
        "location_code": r.6,
        "captured_at": r.7,
        "captured_by": r.8,
        "status": r.9,
        "consumed_by_count_id": r.10,
        "notes": r.11,
        "lines_count": lines.len(),
        "lines": lines,
    }))
}

pub async fn counts_snapshot_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let wh_id = parse_uuid_param(
        body.get("warehouse").and_then(|v| v.as_str()).unwrap_or(""),
        "warehouse",
    )?;
    let scope = require_wh_perm(&state, &user, wh_id, "inventory.manage").await?;
    if body.get("captured_at").is_some() || body.get("counted_at").is_some() {
        return Err(AppError::BadRequest(
            "Snapshot timestamp is assigned strictly by the server.".into(),
        ));
    }
    let notes = body.get("notes").and_then(|v| v.as_str()).unwrap_or("");
    let mut tx = state.pool.begin().await?;
    let loc_id = if let Some(s) = body
        .get("location")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        let lid = parse_uuid_param(s, "location")?;
        let loc_wh: Option<Uuid> =
            sqlx::query_scalar("SELECT warehouse_id FROM mise_stock_locations WHERE id=$1")
                .bind(lid)
                .fetch_optional(&mut *tx)
                .await?;
        if loc_wh != Some(wh_id) {
            return Err(AppError::BadRequest(
                "Location does not belong to the selected warehouse.".into(),
            ));
        }
        lid
    } else {
        get_default_location_tx(&mut tx, wh_id, "main").await?
    };

    let now = Utc::now();
    let snap_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO mise_inventory_count_snapshots
         (id, created_at, updated_at, organization_id, company_id, branch_id, warehouse_id, location_id, captured_at, captured_by_id, status, notes)
         VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$2,$8,'open',$9)",
    )
    .bind(snap_id)
    .bind(now)
    .bind(scope.organization_id)
    .bind(scope.company_id)
    .bind(scope.branch_id)
    .bind(wh_id)
    .bind(loc_id)
    .bind(user.id)
    .bind(notes)
    .execute(&mut *tx)
    .await?;

    // Snapshot all current balances in this location with a consistent read lock.
    let bal_rows: Vec<(Uuid, Uuid, Decimal, i64)> = sqlx::query_as(
        "SELECT product_id, variant_id, on_hand_qty, movement_version
         FROM mise_stock_balances
         WHERE location_id=$1
         ORDER BY variant_id
         FOR SHARE",
    )
    .bind(loc_id)
    .fetch_all(&mut *tx)
    .await?;
    let mut captured = std::collections::BTreeSet::new();
    for (pid, vid, qty, ver) in bal_rows {
        captured.insert(vid);
        sqlx::query(
            "INSERT INTO mise_inventory_count_snapshot_lines
             (id, created_at, snapshot_id, product_id, variant_id, system_qty, movement_version)
             VALUES ($1,$2,$3,$4,$5,$6,$7)",
        )
        .bind(Uuid::new_v4())
        .bind(now)
        .bind(snap_id)
        .bind(pid)
        .bind(vid)
        .bind(qty)
        .bind(ver)
        .execute(&mut *tx)
        .await?;
    }

    // Optional explicit variant_ids allow pinning absent rows (system_qty=0, version=0).
    if let Some(arr) = body.get("variant_ids").and_then(|v| v.as_array()) {
        for v in arr {
            let vid = parse_uuid_param(v.as_str().unwrap_or(""), "variant_ids")?;
            if captured.contains(&vid) {
                continue;
            }
            let (pid, _, _, _) = validate_variant_tx(&mut tx, vid, scope.company_id).await?;
            captured.insert(vid);
            sqlx::query(
                "INSERT INTO mise_inventory_count_snapshot_lines
                 (id, created_at, snapshot_id, product_id, variant_id, system_qty, movement_version)
                 VALUES ($1,$2,$3,$4,$5,0,0)",
            )
            .bind(Uuid::new_v4())
            .bind(now)
            .bind(snap_id)
            .bind(pid)
            .bind(vid)
            .execute(&mut *tx)
            .await?;
        }
    }

    record_audit_event_tx(
        &mut tx,
        "inventory.count_snapshot_created",
        "inventory_count_snapshot",
        &snap_id.to_string(),
        Some(user.id),
        &user.email,
        Some(scope.organization_id),
        Some(scope.company_id),
        Some(scope.branch_id),
        json!({"warehouse": wh_id, "location": loc_id, "captured_at": now, "lines": captured.len()}),
    )
    .await?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(fetch_snapshot_dto(&state, snap_id).await?),
    ))
}

pub async fn counts_snapshot_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<InvQuery>,
) -> AppResult<Json<Vec<Value>>> {
    let user = state.require_user(&headers).await?;
    let whs = scoped_warehouses(
        &state,
        &user,
        "inventory.view",
        q.branch_id.as_deref(),
        q.warehouse_id.as_deref(),
    )
    .await?;
    if whs.is_empty() {
        return Ok(Json(vec![]));
    }
    let wh_ids: Vec<Uuid> = whs.into_iter().map(|w| w.id).collect();
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM mise_inventory_count_snapshots WHERE warehouse_id = ANY($1) ORDER BY captured_at DESC LIMIT 50",
    )
    .bind(&wh_ids)
    .fetch_all(&state.pool)
    .await?;
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        out.push(fetch_snapshot_dto(&state, id).await?);
    }
    Ok(Json(out))
}

pub async fn counts_snapshot_detail(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let snap_id = parse_uuid_param(&id, "id")?;
    let wh_id: Option<Uuid> =
        sqlx::query_scalar("SELECT warehouse_id FROM mise_inventory_count_snapshots WHERE id=$1")
            .bind(snap_id)
            .fetch_optional(&state.pool)
            .await?;
    let wh_id =
        wh_id.ok_or_else(|| AppError::NotFound("Inventory count snapshot not found.".into()))?;
    require_wh_perm(&state, &user, wh_id, "inventory.view").await?;
    Ok(Json(fetch_snapshot_dto(&state, snap_id).await?))
}

pub async fn counts_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<InvQuery>,
) -> AppResult<Json<Vec<Value>>> {
    let user = state.require_user(&headers).await?;
    let whs = scoped_warehouses(
        &state,
        &user,
        "inventory.view",
        q.branch_id.as_deref(),
        q.warehouse_id.as_deref(),
    )
    .await?;
    if whs.is_empty() {
        return Ok(Json(vec![]));
    }
    let include_cost = can_view_cost_wh(&state, user.id, &whs).await?;
    let wh_ids: Vec<Uuid> = whs.into_iter().map(|w| w.id).collect();
    let ids: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM mise_inventory_counts WHERE warehouse_id = ANY($1) ORDER BY created_at DESC").bind(&wh_ids).fetch_all(&state.pool).await?;
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        out.push(fetch_count_dto(&state, id, include_cost).await?);
    }
    Ok(Json(out))
}

pub async fn counts_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let wh_id = parse_uuid_param(
        body.get("warehouse").and_then(|v| v.as_str()).unwrap_or(""),
        "warehouse",
    )?;
    let scope = require_wh_perm(&state, &user, wh_id, "inventory.manage").await?;
    let lines = body
        .get("lines")
        .and_then(|v| v.as_array())
        .filter(|a| !a.is_empty())
        .ok_or_else(|| AppError::field_error("lines", "At least one count line is required."))?;
    if body.get("counted_at").is_some() {
        return Err(AppError::BadRequest(
            "Client-supplied counted_at is forbidden. Capture a server snapshot via POST /api/v1/inventory/counts/snapshot/ before counting.".into(),
        ));
    }
    if body.get("baseline_movement_version").is_some() {
        return Err(AppError::BadRequest(
            "Client-supplied baseline_movement_version is forbidden.".into(),
        ));
    }
    let snapshot_id = match body.get("snapshot_id").and_then(|v| v.as_str()) {
        Some(raw) if !raw.trim().is_empty() => parse_uuid_param(raw.trim(), "snapshot_id")?,
        _ => {
            return Err(AppError::BadRequest(
                "snapshot_id is required. Capture a server snapshot via POST /api/v1/inventory/counts/snapshot/ before physical counting.".into(),
            ));
        }
    };
    let mut tx = state.pool.begin().await?;
    #[allow(clippy::type_complexity)]
    let snap_row: Option<(Uuid, Uuid, DateTime<Utc>, String)> = sqlx::query_as(
        "SELECT warehouse_id, location_id, captured_at, status
         FROM mise_inventory_count_snapshots
         WHERE id=$1 FOR UPDATE",
    )
    .bind(snapshot_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((snap_wh_id, snap_loc_id, counted_at, snap_status)) = snap_row else {
        return Err(AppError::NotFound(
            "Inventory count snapshot not found.".into(),
        ));
    };
    if snap_wh_id != wh_id {
        return Err(AppError::BadRequest(
            "Snapshot belongs to a different warehouse.".into(),
        ));
    }
    if snap_status != "open" {
        return Err(AppError::Conflict(format!(
            "Snapshot {snapshot_id} is already {snap_status}. Capture a new snapshot."
        )));
    }
    let loc_id = if let Some(s) = body
        .get("location")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        let lid = parse_uuid_param(s, "location")?;
        if lid != snap_loc_id {
            return Err(AppError::BadRequest(
                "Location does not match the captured snapshot.".into(),
            ));
        }
        lid
    } else {
        snap_loc_id
    };
    let cnt_id = Uuid::new_v4();
    let now = Utc::now();
    let number = body
        .get("number")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| gen_doc_number("CNT"));
    let notes = body.get("notes").and_then(|v| v.as_str()).unwrap_or("");
    sqlx::query(
        "INSERT INTO mise_inventory_counts
         (id, created_at, updated_at, organization_id, company_id, branch_id, warehouse_id, location_id, number, status, idempotency_key, notes, counted_at, posted_at, created_by_id, posted_by_id, snapshot_id)
         VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,'draft','',$9,$10,NULL,$11,NULL,$12)",
    ).bind(cnt_id).bind(now).bind(scope.organization_id).bind(scope.company_id).bind(scope.branch_id)
     .bind(wh_id).bind(loc_id).bind(&number).bind(notes).bind(counted_at).bind(user.id).bind(snapshot_id).execute(&mut *tx).await?;
    let mut seen_variants = std::collections::BTreeSet::new();
    for item in lines {
        if item.get("baseline_movement_version").is_some() || item.get("system_qty").is_some() {
            return Err(AppError::BadRequest(
                "Client-supplied system_qty or baseline_movement_version is forbidden.".into(),
            ));
        }
        let vid = parse_uuid_param(
            item.get("variant").and_then(|v| v.as_str()).unwrap_or(""),
            "variant",
        )?;
        if !seen_variants.insert(vid) {
            return Err(AppError::BadRequest(
                "Duplicate variant in inventory count document.".into(),
            ));
        }
        let counted = q4(parse_decimal_field(
            item.get("counted_qty").unwrap_or(&Value::Null),
            "counted_qty",
        )
        .map_err(AppError::BadRequest)?);
        if counted < ZERO {
            return Err(AppError::BadRequest(
                "Counted quantity cannot be negative.".into(),
            ));
        }
        let ucost = match item.get("unit_cost") {
            Some(v) => q4(parse_decimal_field(v, "unit_cost").map_err(AppError::BadRequest)?),
            None => ZERO,
        };
        let lnotes = item.get("notes").and_then(|v| v.as_str()).unwrap_or("");
        let (pid, _, _, _) = validate_variant_tx(&mut tx, vid, scope.company_id).await?;
        let snap: Option<(Decimal, i64)> = sqlx::query_as(
            "SELECT system_qty, movement_version FROM mise_inventory_count_snapshot_lines WHERE snapshot_id=$1 AND variant_id=$2",
        )
        .bind(snapshot_id)
        .bind(vid)
        .fetch_optional(&mut *tx)
        .await?;
        let (sys_qty, base_ver) = snap.unwrap_or((ZERO, 0));
        sqlx::query(
            "INSERT INTO mise_inventory_count_lines
             (id, created_at, updated_at, inventory_count_id, product_id, variant_id, system_qty, counted_qty, variance_qty, unit_cost, total_cost_impact, baseline_movement_version, notes)
             VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,0,$10,$11)",
        ).bind(Uuid::new_v4()).bind(now).bind(cnt_id).bind(pid).bind(vid).bind(sys_qty).bind(counted).bind(q4(counted - sys_qty)).bind(ucost).bind(base_ver).bind(lnotes)
         .execute(&mut *tx).await?;
    }
    sqlx::query(
        "UPDATE mise_inventory_count_snapshots SET status='consumed', consumed_by_count_id=$1, updated_at=$2 WHERE id=$3",
    )
    .bind(cnt_id)
    .bind(now)
    .bind(snapshot_id)
    .execute(&mut *tx)
    .await?;
    record_audit_event_tx(
        &mut tx,
        "inventory.count_created",
        "inventory_count",
        &cnt_id.to_string(),
        Some(user.id),
        &user.email,
        Some(scope.organization_id),
        Some(scope.company_id),
        Some(scope.branch_id),
        json!({"number": number, "snapshot_id": snapshot_id, "counted_at": counted_at, "lines": lines.len()}),
    )
    .await?;
    tx.commit().await?;
    let include_cost = user_has_permission(
        &state.pool,
        user.id,
        "finance.view_cost",
        Some(scope.organization_id),
        Some(scope.branch_id),
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(fetch_count_dto(&state, cnt_id, include_cost).await?),
    ))
}

pub async fn count_post(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Option<Json<Value>>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let cnt_id = parse_uuid_param(&id, "id")?;
    let idem = body
        .as_ref()
        .and_then(|b| b.get("idempotency_key"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let wh_id: Option<Uuid> =
        sqlx::query_scalar("SELECT warehouse_id FROM mise_inventory_counts WHERE id=$1")
            .bind(cnt_id)
            .fetch_optional(&state.pool)
            .await?;
    let wh_id = wh_id.ok_or_else(|| AppError::NotFound("Inventory count not found.".into()))?;
    let scope = require_wh_perm(&state, &user, wh_id, "inventory.manage").await?;

    let mut tx = state.pool.begin().await?;
    let (org_id, loc_id, number, status, cur_idem, counted_at, snapshot_id): (Uuid, Uuid, String, String, String, DateTime<Utc>, Option<Uuid>) = sqlx::query_as(
        "SELECT organization_id, location_id, number, status, idempotency_key, counted_at, snapshot_id FROM mise_inventory_counts WHERE id=$1 FOR UPDATE",
    ).bind(cnt_id).fetch_one(&mut *tx).await?;
    if !idem.is_empty() {
        let holder: Option<String> = sqlx::query_scalar("SELECT number FROM mise_inventory_counts WHERE organization_id=$1 AND idempotency_key=$2 AND id <> $3 LIMIT 1")
            .bind(org_id).bind(&idem).bind(cnt_id).fetch_optional(&mut *tx).await?;
        if let Some(h) = holder {
            return Err(AppError::Conflict(format!(
                "Idempotency key '{idem}' was already used by count {h}."
            )));
        }
    }
    if !idem.is_empty() && cur_idem == idem && status == "posted" {
        tx.commit().await?;
        let include_cost = user_has_permission(
            &state.pool,
            user.id,
            "finance.view_cost",
            Some(scope.organization_id),
            Some(scope.branch_id),
        )
        .await?;
        return Ok(Json(fetch_count_dto(&state, cnt_id, include_cost).await?));
    }
    if status != "draft" && status != "in_progress" {
        return Err(AppError::Conflict(format!(
            "Inventory count {number} is already {status}."
        )));
    }
    if snapshot_id.is_none() {
        return Err(AppError::ConflictJson(json!({
            "code": "stale_inventory_count",
            "reason": "legacy_draft_no_snapshot",
            "detail": format!(
                "Inventory count {number} was created without a trusted server snapshot. Capture a new snapshot and recount before posting."
            ),
            "action_required": "recount",
            "counted_at": counted_at,
            "conflicts": [],
        })));
    }
    let loc = load_location_ctx_tx(&mut tx, loc_id).await?;
    #[allow(clippy::type_complexity)]
    let lines: Vec<(Uuid, Uuid, Uuid, String, Decimal, Decimal, i64, Decimal, Decimal, String)> = sqlx::query_as(
        "SELECT l.id, l.product_id, l.variant_id, v.sku, l.system_qty, l.counted_qty, l.baseline_movement_version, l.unit_cost, COALESCE(v.purchase_price, p.purchase_price), l.notes
         FROM mise_inventory_count_lines l JOIN mise_product_variants v ON v.id = l.variant_id JOIN mise_products p ON p.id = l.product_id
         WHERE l.inventory_count_id=$1 ORDER BY l.variant_id, l.id",
    ).bind(cnt_id).fetch_all(&mut *tx).await?;
    if lines.is_empty() {
        return Err(AppError::BadRequest(
            "Inventory count must contain at least one line.".into(),
        ));
    }

    // Lock all balances in deterministic variant_id order and verify movement_version BEFORE any mutation.
    let mut locked = Vec::with_capacity(lines.len());
    let mut conflicts = Vec::new();
    for line in &lines {
        let bal = lock_or_create_balance_tx(&mut tx, &loc, line.1, line.2).await?;
        if bal.movement_version != line.6 || bal.on_hand_qty != line.4 {
            conflicts.push(json!({
                "variant": line.2,
                "sku": line.3,
                "baseline_qty": fmt4(line.4),
                "current_qty": fmt4(bal.on_hand_qty),
                "counted_qty": fmt4(line.5),
                "baseline_movement_version": line.6,
                "current_movement_version": bal.movement_version,
                "counted_at": counted_at,
            }));
        }
        locked.push(bal);
    }
    if !conflicts.is_empty() {
        return Err(AppError::ConflictJson(json!({
            "code": "stale_inventory_count",
            "detail": format!(
                "Inventory count {number} is outdated: stock movements occurred after counted_at. Please recount before posting."
            ),
            "action_required": "recount",
            "counted_at": counted_at,
            "conflicts": conflicts,
        })));
    }

    let now = Utc::now();
    for (
        (lid, prod_id, var_id, sku, sys_qty_snap, counted, _base_ver, ucost, eff_cost, lnotes),
        bal,
    ) in lines.iter().zip(locked.iter())
    {
        let sys_qty = *sys_qty_snap;
        let variance = q4(*counted - sys_qty);
        let note = if lnotes.is_empty() {
            format!("Inventory count {number}")
        } else {
            lnotes.clone()
        };
        let (line_uc, impact) = if variance > ZERO {
            let cost = if *ucost > ZERO {
                *ucost
            } else if bal.avg_unit_cost > ZERO {
                bal.avg_unit_cost
            } else {
                *eff_cost
            };
            let (_, _, uc, tc) = receive_stock_tx(
                &mut tx,
                &loc,
                *prod_id,
                *var_id,
                variance,
                cost,
                "count_gain",
                &gen_batch_number("CNT"),
                None,
                Some(now),
                None,
                "inventory_count",
                &cnt_id.to_string(),
                &number,
                &format!("cnt:{cnt_id}:{lid}:gain"),
                &note,
                Some(user.id),
            )
            .await?;
            (uc, tc)
        } else if variance < ZERO {
            let (_, uc, tc, _) = issue_stock_fifo_tx(
                &mut tx,
                &loc,
                *prod_id,
                *var_id,
                sku,
                variance.abs(),
                "count_loss",
                "inventory_count",
                &cnt_id.to_string(),
                &number,
                &format!("cnt:{cnt_id}:{lid}:loss"),
                false,
                true,
                Some(now),
                &note,
                Some(user.id),
            )
            .await?;
            (uc, q4(-tc))
        } else {
            (bal.avg_unit_cost, ZERO)
        };
        // Preserve original system_qty snapshot, counted_at, and created_by_id!
        sqlx::query("UPDATE mise_inventory_count_lines SET variance_qty=$1, unit_cost=$2, total_cost_impact=$3, updated_at=$4 WHERE id=$5")
            .bind(variance).bind(line_uc).bind(impact).bind(now).bind(lid).execute(&mut *tx).await?;
    }
    let final_idem = if !idem.is_empty() && cur_idem.is_empty() {
        idem
    } else {
        cur_idem
    };
    sqlx::query("UPDATE mise_inventory_counts SET status='posted', posted_at=$1, posted_by_id=$2, idempotency_key=$3, updated_at=$1 WHERE id=$4")
        .bind(now).bind(user.id).bind(&final_idem).bind(cnt_id).execute(&mut *tx).await?;
    record_audit_event_tx(
        &mut tx,
        "inventory.count_posted",
        "inventory_count",
        &cnt_id.to_string(),
        Some(user.id),
        &user.email,
        Some(scope.organization_id),
        Some(scope.company_id),
        Some(scope.branch_id),
        json!({"number": number, "lines": lines.len(), "counted_at": counted_at}),
    )
    .await?;
    tx.commit().await?;
    let include_cost = user_has_permission(
        &state.pool,
        user.id,
        "finance.view_cost",
        Some(scope.organization_id),
        Some(scope.branch_id),
    )
    .await?;
    Ok(Json(fetch_count_dto(&state, cnt_id, include_cost).await?))
}

pub async fn rebuild_stock_balances_for_company(
    tx: &mut Transaction<'_, Postgres>,
    company_id: Option<Uuid>,
) -> AppResult<i64> {
    if let Some(cid) = company_id {
        sqlx::query("DELETE FROM mise_stock_balances WHERE company_id=$1")
            .bind(cid)
            .execute(&mut **tx)
            .await?;
    } else {
        sqlx::query("DELETE FROM mise_stock_balances")
            .execute(&mut **tx)
            .await?;
    }
    #[allow(clippy::type_complexity)]
    let rows: Vec<(Uuid, Uuid, Uuid, Uuid, Uuid, Uuid, Uuid, Decimal, Decimal, i64)> = sqlx::query_as(
        "SELECT organization_id, company_id, branch_id, warehouse_id, location_id, product_id, variant_id,
                SUM(CASE WHEN direction = 'in' THEN qty ELSE -qty END)::numeric(18,4) AS net_qty,
                SUM(CASE WHEN direction = 'in' THEN total_cost ELSE -total_cost END)::numeric(18,4) AS net_val,
                COUNT(*)::bigint AS mov_cnt
         FROM mise_stock_movements
         WHERE ($1::uuid IS NULL OR company_id = $1)
         GROUP BY organization_id, company_id, branch_id, warehouse_id, location_id, product_id, variant_id",
    ).bind(company_id).fetch_all(&mut **tx).await?;

    let res_rows: Vec<(Uuid, Uuid, Decimal)> = sqlx::query_as(
        "SELECT location_id, variant_id, SUM(qty)::numeric(18,4)
         FROM mise_stock_reservations
         WHERE status = 'active' AND ($1::uuid IS NULL OR company_id = $1)
         GROUP BY location_id, variant_id",
    )
    .bind(company_id)
    .fetch_all(&mut **tx)
    .await?;

    let now = Utc::now();
    let mut rebuilt = 0i64;
    for (oid, cid, bid, wid, lid, pid, vid, net_qty, net_val, mov_cnt) in rows {
        let on_hand = q4(net_qty);
        let val = if on_hand > ZERO && net_val > ZERO {
            q4(net_val)
        } else {
            ZERO
        };
        let avg = if on_hand > ZERO {
            q4(val / on_hand)
        } else {
            ZERO
        };
        let reserved = res_rows
            .iter()
            .find(|(rl, rv, _)| *rl == lid && *rv == vid)
            .map(|(_, _, q)| q4(*q))
            .unwrap_or(ZERO);
        sqlx::query(
            "INSERT INTO mise_stock_balances
             (id, created_at, updated_at, organization_id, company_id, branch_id, warehouse_id, location_id, product_id, variant_id,
              on_hand_qty, reserved_qty, total_value, avg_unit_cost, movement_version)
             VALUES ($1,$2,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)",
        ).bind(Uuid::new_v4()).bind(now).bind(oid).bind(cid).bind(bid).bind(wid).bind(lid).bind(pid).bind(vid)
         .bind(on_hand).bind(reserved).bind(val).bind(avg).bind(mov_cnt).execute(&mut **tx).await?;
        rebuilt += 1;
    }
    Ok(rebuilt)
}

pub async fn rebuild_balances(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let br_ids = get_accessible_branch_ids(&state.pool, user.id, None, None).await?;
    if br_ids.is_empty() {
        return Err(AppError::Forbidden(
            "inventory.manage permission is required.".into(),
        ));
    }
    let branches: Vec<(Uuid, Uuid, Uuid)> = sqlx::query_as(
        "SELECT id, organization_id, company_id FROM mise_branches WHERE id = ANY($1)",
    )
    .bind(&br_ids)
    .fetch_all(&state.pool)
    .await?;
    let mut allowed = false;
    let mut companies = std::collections::BTreeSet::new();
    for (bid, oid, cid) in branches {
        if user_has_permission(
            &state.pool,
            user.id,
            "inventory.manage",
            Some(oid),
            Some(bid),
        )
        .await?
        {
            allowed = true;
            companies.insert(cid);
        }
    }
    if !allowed {
        return Err(AppError::Forbidden(
            "inventory.manage permission is required.".into(),
        ));
    }
    let mut tx = state.pool.begin().await?;
    let mut rebuilt = 0i64;
    for cid in companies {
        rebuilt += rebuild_stock_balances_for_company(&mut tx, Some(cid)).await?;
    }
    tx.commit().await?;
    Ok(Json(json!({ "rebuilt_balances": rebuilt })))
}
