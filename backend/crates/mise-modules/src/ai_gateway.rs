//! Sprint 05 Tier-2 AI Plug-in Gateway (Mock/Stub Provider default).
//!
//! Designed so a real multimodal provider (e.g. Gemini Flash for AZ/RU voice + invoice OCR +
//! tool-calling Owner Copilot) can be plugged in via `MISE_AI_PROVIDER=gemini` + `MISE_AI_API_KEY`
//! without touching POS, Inventory, or UI contracts.
//!
//! Every response explicitly includes `"is_stub": true` when served by `MockAiProvider`.
//! AI NEVER writes directly to money or stock tables — it only returns drafts or read-only answers.

use axum::extract::State;
use axum::http::HeaderMap;
use axum::Json;
use mise_core::decimal::{fmt2, fmt4, q2, ZERO};
use mise_core::rbac::user_has_permission;
use mise_core::tenancy::{assert_branch_access, parse_uuid_param};
use mise_core::{AppError, AppResult};
use regex::Regex;
use rust_decimal::Decimal;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::intelligence::{compute_alerts, compute_menu_matrix};
use crate::pos::{fetch_branch_pos_analytics, opt_str, require_branch_perm};
use crate::state::AppState;

pub async fn status(State(state): State<AppState>, headers: HeaderMap) -> AppResult<Json<Value>> {
    let _ = state.require_user(&headers).await?;
    let is_stub = state.config.ai_provider != "gemini" || state.config.ai_api_key.is_empty();
    Ok(Json(json!({
        "provider": if is_stub { "mock" } else { state.config.ai_provider.as_str() },
        "model": state.config.ai_model,
        "is_stub": is_stub,
        "ready": true,
        "features": ["voice_order", "scan_invoice", "owner_copilot"],
    })))
}

fn parse_qty_word(text: &str) -> Decimal {
    let t = text.to_ascii_lowercase();
    if let Ok(re) = Regex::new(r"\b(\d+)\b") {
        if let Some(m) = re.find(&t) {
            if let Ok(n) = m.as_str().parse::<i64>() {
                if n > 0 && n <= 20 {
                    return Decimal::from(n);
                }
            }
        }
    }
    if t.contains("четыре") || t.contains("dörd") || t.contains("dord") || t.contains("four")
    {
        Decimal::from(4)
    } else if t.contains("три") || t.contains("üç") || t.contains("uc") || t.contains("three")
    {
        Decimal::from(3)
    } else if t.contains("два") || t.contains("две") || t.contains("iki") || t.contains("two")
    {
        Decimal::from(2)
    } else {
        Decimal::from(1)
    }
}

pub async fn voice_order(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let branch_id = parse_uuid_param(&opt_str(&body, "branch_id"), "branch_id")?;
    let scope = require_branch_perm(&state, &user, branch_id, "pos.sell").await?;

    let raw_text = opt_str(&body, "text_hint");
    let transcript = if !raw_text.is_empty() {
        raw_text
    } else {
        "3-cü masa, iki toyuq dönər lavaşda soğansız və iki ayran".to_string()
    };
    let lower = transcript.to_lowercase();

    // Detect order type & table number
    let order_type = if lower.contains("с собой")
        || lower.contains("özü ilə")
        || lower.contains("ozu ile")
        || lower.contains("takeaway")
        || lower.contains("пакет")
    {
        "takeaway"
    } else {
        "dine_in"
    };

    let mut table_id: Option<Uuid> = None;
    let mut table_name: Option<String> = None;
    if order_type == "dine_in" {
        if let Ok(re) = Regex::new(
            r"(\d+)\s*(?:-?\s*(?:cü|ci|cu|cü|й)?\s*(?:masa|стол|table)|(?:masa|стол|table))|(?:masa|стол|table)\s*#?\s*(\d+)",
        ) {
            if let Some(cap) = re.captures(&lower) {
                let num = cap
                    .get(1)
                    .or_else(|| cap.get(2))
                    .map(|m| m.as_str())
                    .unwrap_or("");
                if !num.is_empty() {
                    let tcode = format!("T{num}");
                    let row: Option<(Uuid, String)> = sqlx::query_as(
                        "SELECT id, name FROM mise_dining_tables WHERE branch_id=$1 AND (code=$2 OR name ILIKE $3) LIMIT 1",
                    )
                    .bind(branch_id)
                    .bind(&tcode)
                    .bind(format!("%{num}%"))
                    .fetch_optional(&state.pool)
                    .await?;
                    if let Some((tid, tname)) = row {
                        table_id = Some(tid);
                        table_name = Some(tname);
                    }
                }
            }
        }
    }

    // Load real branch menu items & modifiers for stub matching
    let menu: Vec<(Uuid, Uuid, String, String, Decimal)> = sqlx::query_as(
        "SELECT v.id, p.id, p.name, v.sku, COALESCE(v.retail_price, p.retail_price)::numeric(18,4)
         FROM mise_product_variants v JOIN mise_products p ON p.id = v.product_id
         WHERE v.company_id=$1 AND p.is_active=true AND p.is_archived=false
           AND p.product_type IN ('dish', 'goods')
         ORDER BY p.product_type ASC, p.name ASC",
    )
    .bind(scope.company_id)
    .fetch_all(&state.pool)
    .await?;

    let all_mods: Vec<(Uuid, String, Value, Decimal)> = sqlx::query_as(
        "SELECT id, code, name_i18n, price_delta FROM mise_modifiers
         WHERE group_id IN (SELECT id FROM mise_modifier_groups WHERE company_id=$1) AND is_active=true",
    )
    .bind(scope.company_id)
    .fetch_all(&state.pool)
    .await?;

    let mut matched_mod_ids: Vec<Uuid> = Vec::new();
    let mut matched_mod_names: Vec<String> = Vec::new();
    let mut matched_mod_delta = ZERO;
    let mod_triggers: &[(&str, &[&str])] = &[
        ("LAVASH", &["лаваш", "lavaş", "lavas", "lavash"]),
        ("BREAD", &["хлеб", "çörək", "corek", "bread"]),
        ("TOMBIK", &["томбик", "tombik"]),
        ("PLATE", &["порци", "porsiyon", "plate"]),
        ("LARGE", &["больш", "böyük", "boyuk", "double", "large"]),
        (
            "NO_ONION",
            &["без лука", "soğansız", "sogansiz", "no onion"],
        ),
        ("SPICY", &["остр", "acılı", "acili", "spicy"]),
        ("NO_SAUCE", &["без соус", "soussuz", "no sauce"]),
        ("EXTRA_CHEESE", &["сыр", "pendir", "cheese"]),
        (
            "EXTRA_MEAT",
            &["доп мяс", "əlavə ət", "elave et", "extra meat"],
        ),
    ];
    for (code, words) in mod_triggers {
        if words.iter().any(|w| lower.contains(w)) {
            if let Some((mid, _mc, ni18n, pd)) = all_mods.iter().find(|m| m.1 == *code) {
                matched_mod_ids.push(*mid);
                let label = ni18n
                    .get("ru")
                    .or_else(|| ni18n.get("az"))
                    .and_then(|v| v.as_str())
                    .unwrap_or(code)
                    .to_string();
                matched_mod_names.push(label);
                matched_mod_delta = q2(matched_mod_delta + *pd);
            }
        }
    }

    let mut lines: Vec<Value> = Vec::new();
    let segments: Vec<&str> = lower
        .split([',', ';'])
        .flat_map(|s| s.split(" və "))
        .flat_map(|s| s.split(" и "))
        .collect();

    let item_keywords: &[(&str, &[&str])] = &[
        (
            "DONER-CHICK",
            &[
                "курин",
                "toyuq",
                "chicken",
                "дёнер",
                "донер",
                "dönər",
                "doner",
            ],
        ),
        (
            "DONER-BEEF",
            &["говяж", "мясн", "ət dönər", "et doner", "beef"],
        ),
        ("DRK-AYRAN", &["айран", "ayran"]),
        ("DRK-COLA", &["кола", "cola", "coca"]),
        ("DRK-WATER", &["вод", "su ", "water"]),
        ("SIDE-FRIES", &["фри", "kartof", "fries"]),
        ("SOUP-MERCI", &["суп", "мерджи", "mərci", "merci", "soup"]),
    ];

    for seg in segments {
        let seg_t = seg.trim();
        if seg_t.is_empty() {
            continue;
        }
        // Check beef before generic doner
        let mut hit_sku: Option<&str> = None;
        if seg_t.contains("говяж")
            || seg_t.contains("ət dönər")
            || seg_t.contains("et doner")
            || seg_t.contains("beef")
        {
            hit_sku = Some("DONER-BEEF");
        } else {
            for (sku, words) in item_keywords {
                if words.iter().any(|w| seg_t.contains(w)) {
                    hit_sku = Some(sku);
                    break;
                }
            }
        }
        if let Some(sku) = hit_sku {
            if let Some((vid, pid, pname, psku, price)) = menu.iter().find(|m| m.3.starts_with(sku))
            {
                let qty = parse_qty_word(seg_t);
                let is_doner = sku.starts_with("DONER-");
                let unit_price = if is_doner {
                    q2(*price + matched_mod_delta)
                } else {
                    q2(*price)
                };
                lines.push(json!({
                    "variant_id": vid,
                    "product_id": pid,
                    "product_name": pname,
                    "sku": psku,
                    "qty": fmt4(qty),
                    "unit_price": fmt2(unit_price),
                    "modifier_ids": if is_doner { matched_mod_ids.clone() } else { vec![] },
                    "modifier_names": if is_doner { matched_mod_names.clone() } else { vec![] },
                }));
            }
        }
    }

    Ok(Json(json!({
        "is_stub": true,
        "provider": "mock",
        "transcript": transcript,
        "order_type": order_type,
        "table_id": table_id,
        "table_name": table_name,
        "lines": lines,
        "note": "AI stub mode: deterministic RU/AZ keyword parser over live branch menu.",
    })))
}

pub async fn scan_invoice(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let branch_id = parse_uuid_param(&opt_str(&body, "branch_id"), "branch_id")?;
    let scope = assert_branch_access(&state.pool, &user, branch_id).await?;
    let ok = user_has_permission(
        &state.pool,
        user.id,
        "purchasing.manage",
        Some(scope.organization_id),
        Some(branch_id),
    )
    .await?
        || user_has_permission(
            &state.pool,
            user.id,
            "inventory.manage",
            Some(scope.organization_id),
            Some(branch_id),
        )
        .await?;
    if !ok {
        return Err(AppError::Forbidden(
            "Permission 'purchasing.manage' or 'inventory.manage' is required.".into(),
        ));
    }

    let supplier: Option<(Uuid, String)> = sqlx::query_as(
        "SELECT id, name FROM mise_suppliers WHERE company_id=$1 AND is_active=true ORDER BY name ASC LIMIT 1",
    )
    .bind(scope.company_id)
    .fetch_optional(&state.pool)
    .await?;

    let ingredients: Vec<(Uuid, Uuid, String, String, String, Decimal)> = sqlx::query_as(
        "SELECT v.id, p.id, p.name, v.sku, u.symbol, COALESCE(v.purchase_price, p.purchase_price, 0)::numeric(18,4)
         FROM mise_product_variants v
         JOIN mise_products p ON p.id = v.product_id
         JOIN mise_uoms u ON u.id = p.base_uom_id
         WHERE v.company_id=$1 AND p.product_type IN ('ingredient', 'goods')
           AND p.is_active=true AND p.is_archived=false
         ORDER BY (p.product_type='ingredient') DESC, p.name ASC
         LIMIT 4",
    )
    .bind(scope.company_id)
    .fetch_all(&state.pool)
    .await?;

    let mut lines = Vec::new();
    let mut price_alerts = Vec::new();
    for (idx, (vid, pid, name, sku, uom, prev_price)) in ingredients.into_iter().enumerate() {
        let qty = if idx == 0 {
            Decimal::from(25)
        } else {
            Decimal::from(10)
        };
        // Simulate a realistic +14% supplier hike on the first line so UI highlights price alerts
        let scanned_price = if idx == 0 && prev_price > ZERO {
            q2(prev_price * Decimal::new(114, 2))
        } else {
            q2(prev_price)
        };
        let spike_pct = if prev_price > ZERO && scanned_price > prev_price {
            Some(q2(
                ((scanned_price - prev_price) / prev_price) * Decimal::from(100)
            ))
        } else {
            None
        };
        if let Some(pct) = spike_pct {
            if pct >= Decimal::from(10) {
                price_alerts.push(json!({
                    "sku": sku,
                    "product_name": name,
                    "previous_price": fmt2(prev_price),
                    "scanned_price": fmt2(scanned_price),
                    "spike_percent": fmt2(pct),
                }));
            }
        }
        lines.push(json!({
            "variant_id": vid,
            "product_id": pid,
            "product_name": name,
            "sku": sku,
            "uom_symbol": uom,
            "qty": fmt4(qty),
            "previous_unit_cost": fmt2(prev_price),
            "unit_cost": fmt2(scanned_price),
            "line_total": fmt2(q2(qty * scanned_price)),
            "price_spike_percent": spike_pct.map(fmt2),
            "confidence": "0.96",
        }));
    }

    Ok(Json(json!({
        "is_stub": true,
        "provider": "mock",
        "filename": opt_str(&body, "filename"),
        "invoice_number": format!("INV-DEMO-{}", chrono::Utc::now().format("%m%d")),
        "supplier_id": supplier.as_ref().map(|s| s.0),
        "supplier_name": supplier.as_ref().map(|s| s.1.as_str()).unwrap_or("Demo Supplier"),
        "lines": lines,
        "price_alerts": price_alerts,
        "note": "AI OCR stub mode: generated from live branch ingredients with simulated +14% hike detection.",
    })))
}

pub async fn owner_copilot(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let branch_id = parse_uuid_param(&opt_str(&body, "branch_id"), "branch_id")?;
    let scope = require_branch_perm(&state, &user, branch_id, "finance.view_reports").await?;
    let question = opt_str(&body, "question");
    let lower = question.to_lowercase();
    let lang = {
        let l = opt_str(&body, "lang");
        if l.is_empty() {
            "ru".to_string()
        } else {
            l
        }
    };
    let include_profit = user_has_permission(
        &state.pool,
        user.id,
        "finance.view_cost",
        Some(scope.organization_id),
        Some(branch_id),
    )
    .await?
        && user_has_permission(
            &state.pool,
            user.id,
            "finance.view_profit",
            Some(scope.organization_id),
            Some(branch_id),
        )
        .await?;

    let analytics =
        fetch_branch_pos_analytics(&state.pool, branch_id, "today", include_profit).await?;
    let alerts_val = compute_alerts(&state.pool, branch_id, include_profit).await?;
    let matrix = if include_profit {
        Some(compute_menu_matrix(&state.pool, branch_id).await?)
    } else {
        None
    };

    let active_skewers: Vec<(String, Decimal, Decimal)> = sqlx::query_as(
        "SELECT s.number, s.expected_cooked_kg, COALESCE(b.remaining_qty, 0)::numeric(18,4)
         FROM mise_skewer_batches s
         LEFT JOIN mise_stock_batches b ON b.id = s.output_batch_id
         WHERE s.branch_id=$1 AND s.status='active'
         ORDER BY s.mounted_at DESC LIMIT 3",
    )
    .bind(branch_id)
    .fetch_all(&state.pool)
    .await?;

    let net_sales = analytics["net_sales"].as_str().unwrap_or("0.00");
    let sales_cnt = analytics["sales_count"].as_i64().unwrap_or(0);
    let total_alerts = alerts_val["total_alerts"].as_u64().unwrap_or(0);
    let high_alerts = alerts_val["high_severity_count"].as_u64().unwrap_or(0);
    let gross_profit = analytics
        .get("gross_profit")
        .and_then(|v| v.as_str())
        .unwrap_or("—");

    let mut links = Vec::new();
    let answer = if lower.contains("отмен")
        || lower.contains("воров")
        || lower.contains("алерт")
        || lower.contains("ləğv")
        || lower.contains("alert")
        || lower.contains("void")
        || lower.contains("fraud")
    {
        links.push(json!({ "label": "Радар алертов", "route": "/intelligence" }));
        if lang == "az" {
            format!(
                "Hazırda filial üzrə {total_alerts} siqnal var (kritik: {high_alerts}). Detallar üçün Radar bölməsinə baxın."
            )
        } else if lang == "en" {
            format!(
                "There are currently {total_alerts} radar alerts for this branch ({high_alerts} high severity). Open Intelligence Radar for breakdown."
            )
        } else {
            format!(
                "Сейчас по филиалу {total_alerts} сигналов контроля (критичных: {high_alerts}). Откройте «Аналитика и радар», чтобы проверить отмены, расхождения кассы и вертела."
            )
        }
    } else if lower.contains("вертел")
        || lower.contains("мяс")
        || lower.contains("şiş")
        || lower.contains("ət")
        || lower.contains("skewer")
        || lower.contains("meat")
    {
        links.push(json!({ "label": "Вертел и техкарты", "route": "/restaurant/skewers" }));
        if let Some((snum, exp_kg, rem_kg)) = active_skewers.first() {
            let est_portions = (*rem_kg / Decimal::new(1, 1)).floor();
            format!(
                "Активный вертел {snum}: осталось {} кг из {} кг (~{} порций по 100 г).",
                fmt4(*rem_kg),
                fmt4(*exp_kg),
                est_portions
            )
        } else {
            "Сейчас нет активного вертела. Запустите новый вертел в разделе «Вертел и техкарты»."
                .to_string()
        }
    } else if lower.contains("марж")
        || lower.contains("прибыл")
        || lower.contains("блюд")
        || lower.contains("mənfəət")
        || lower.contains("margin")
        || lower.contains("menu")
    {
        links.push(json!({ "label": "Меню-инженерия", "route": "/intelligence" }));
        let top_star = matrix
            .as_ref()
            .and_then(|m| m["items"].as_array())
            .and_then(|arr| arr.first())
            .and_then(|it| it["product_name"].as_str())
            .unwrap_or("—");
        format!(
            "Сегодня: {sales_cnt} продаж, чистая выручка {net_sales} ₼, валовая прибыль {gross_profit} ₼ (по FIFO). Лидер продаж: {top_star}."
        )
    } else {
        links.push(json!({ "label": "Сводка", "route": "/dashboard" }));
        links.push(json!({ "label": "Радар", "route": "/intelligence" }));
        let skewer_line = active_skewers
            .first()
            .map(|(n, _, rem)| format!(" · Вертел {n}: остаток {} кг", fmt4(*rem)))
            .unwrap_or_default();
        if lang == "az" {
            format!(
                "Bu gün: {sales_cnt} satış, xalis dövriyyə {net_sales} ₼, ümumi mənfəət {gross_profit} ₼. Siqnallar: {total_alerts}{skewer_line}."
            )
        } else if lang == "en" {
            format!(
                "Today: {sales_cnt} sales, net revenue {net_sales} ₼, gross profit {gross_profit} ₼. Alerts: {total_alerts}{skewer_line}."
            )
        } else {
            format!(
                "Сегодня: {sales_cnt} чеков, чистая выручка {net_sales} ₼, валовая прибыль {gross_profit} ₼. Активных сигналов контроля: {total_alerts}{skewer_line}."
            )
        }
    };

    Ok(Json(json!({
        "is_stub": true,
        "provider": "mock",
        "question": question,
        "answer": answer,
        "links": links,
        "metrics_snapshot": {
            "sales_count": sales_cnt,
            "net_sales": net_sales,
            "total_alerts": total_alerts,
            "active_skewers": active_skewers.len(),
        },
        "note": "AI Copilot stub mode: 100% live PostgreSQL metrics with deterministic intent routing.",
    })))
}
