use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use chrono::{DateTime, Utc};
use mise_core::audit::record_audit_event;
use mise_core::rbac::user_has_permission;
use mise_core::tenancy::{
    assert_branch_access, assert_company_access, get_accessible_branch_ids, parse_uuid_param,
};
use mise_core::{AppError, AppResult};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::state::AppState;

const VALID_MODES: &[&str] = &["retail", "restaurant", "services", "hybrid"];
const VALID_SUB_MODES: &[&str] = &["retail", "restaurant", "services"];

pub fn business_modes() -> Value {
    json!([
        {
            "code": "retail",
            "labels": {"ru": "Розница", "az": "Pərakəndə", "en": "Retail"},
            "description": {
                "ru": "Поиск, штрихкоды, варианты, остатки и возвраты по чеку",
                "az": "Axtarış, ştrix-kodlar, variantlar, qalıqlar və çek üzrə qaytarma",
                "en": "Search, barcodes, variants, stock tracking, and receipt returns"
            }
        },
        {
            "code": "restaurant",
            "labels": {"ru": "Общепит", "az": "Restoran və Kafe", "en": "Restaurant"},
            "description": {
                "ru": "Столы, зал, состав заказа, модификаторы и кухня",
                "az": "Masalar, zal, sifariş tərkibi, modifikatorlar və mətbəx",
                "en": "Tables, floor plan, order modifiers, and kitchen workflow"
            }
        },
        {
            "code": "services",
            "labels": {"ru": "Услуги", "az": "Xidmətlər", "en": "Services"},
            "description": {
                "ru": "Работы без списания склада, мастера, запись и ресурсы",
                "az": "Anbar silinməsi olmadan işlər, ustalar, yazı və resurslar",
                "en": "Non-stock services, staff assignment, scheduling, and resources"
            }
        },
        {
            "code": "hybrid",
            "labels": {"ru": "Гибрид", "az": "Hibrid", "en": "Hybrid"},
            "description": {
                "ru": "Товары, блюда и услуги в одном чеке и единой смене",
                "az": "Mallar, yeməklər və xidmətlər tək çekdə və vahid növbədə",
                "en": "Combine retail goods, dining, and services in one operation"
            }
        }
    ])
}

pub fn industry_templates() -> Value {
    json!([
        {
            "code": "general_store",
            "recommended_mode": "retail",
            "enabled_modes": ["retail"],
            "labels": {"ru": "Универсальный магазин", "az": "Universal mağaza", "en": "General Store"},
            "feature_flags": {"barcodes": true, "variants": false, "tables": false, "appointments": false, "serial_numbers": false, "expiry_dates": false},
            "attributes": [
                {"key": "sku", "label": {"ru": "Артикул", "az": "Artikul", "en": "SKU"}, "type": "text"},
                {"key": "brand", "label": {"ru": "Бренд", "az": "Brend", "en": "Brand"}, "type": "text"}
            ],
            "default_categories": [
                {"code": "general_goods", "name_i18n": {"ru": "Основные товары", "az": "Əsas mallar", "en": "General Goods"}}
            ]
        },
        {
            "code": "grocery",
            "recommended_mode": "retail",
            "enabled_modes": ["retail"],
            "labels": {"ru": "Продуктовый магазин", "az": "Ərzaq mağazası", "en": "Grocery"},
            "feature_flags": {"barcodes": true, "variants": false, "tables": false, "appointments": false, "serial_numbers": false, "expiry_dates": true},
            "attributes": [
                {"key": "unit", "label": {"ru": "Единица", "az": "Ölçü vahidi", "en": "Unit"}, "type": "select"},
                {"key": "expiry_date", "label": {"ru": "Срок годности", "az": "Yararlılıq müddəti", "en": "Expiry Date"}, "type": "date"}
            ],
            "default_categories": [
                {"code": "fresh_food", "name_i18n": {"ru": "Свежие продукты", "az": "Təzə məhsullar", "en": "Fresh Food"}},
                {"code": "beverages", "name_i18n": {"ru": "Напитки", "az": "İçkilər", "en": "Beverages"}}
            ]
        },
        {
            "code": "clothing",
            "recommended_mode": "retail",
            "enabled_modes": ["retail"],
            "labels": {"ru": "Одежда и обувь", "az": "Geyim və ayaqqabı", "en": "Clothing"},
            "feature_flags": {"barcodes": true, "variants": true, "tables": false, "appointments": false, "serial_numbers": false, "expiry_dates": false},
            "attributes": [
                {"key": "size", "label": {"ru": "Размер", "az": "Ölçü", "en": "Size"}, "type": "select"},
                {"key": "color", "label": {"ru": "Цвет", "az": "Rəng", "en": "Color"}, "type": "text"},
                {"key": "season", "label": {"ru": "Сезон", "az": "Mövsüm", "en": "Season"}, "type": "select"}
            ],
            "default_categories": [
                {"code": "apparel", "name_i18n": {"ru": "Одежда", "az": "Geyim", "en": "Apparel"}},
                {"code": "footwear", "name_i18n": {"ru": "Обувь", "az": "Ayaqqabı", "en": "Footwear"}}
            ]
        },
        {
            "code": "electronics",
            "recommended_mode": "retail",
            "enabled_modes": ["retail"],
            "labels": {"ru": "Электроника", "az": "Elektronika", "en": "Electronics"},
            "feature_flags": {"barcodes": true, "variants": true, "tables": false, "appointments": false, "serial_numbers": true, "expiry_dates": false},
            "attributes": [
                {"key": "brand", "label": {"ru": "Бренд", "az": "Brend", "en": "Brand"}, "type": "text"},
                {"key": "model", "label": {"ru": "Модель", "az": "Model", "en": "Model"}, "type": "text"},
                {"key": "storage", "label": {"ru": "Память", "az": "Yaddaş", "en": "Storage"}, "type": "select"},
                {"key": "warranty_months", "label": {"ru": "Гарантия (мес.)", "az": "Zəmanət (ay)", "en": "Warranty (mo)"}, "type": "number"}
            ],
            "default_categories": [
                {"code": "audio", "name_i18n": {"ru": "Аудио и наушники", "az": "Audio və qulaqlıqlar", "en": "Audio"}},
                {"code": "devices", "name_i18n": {"ru": "Устройства", "az": "Cihazlar", "en": "Devices"}}
            ]
        },
        {
            "code": "cosmetics",
            "recommended_mode": "retail",
            "enabled_modes": ["retail"],
            "labels": {"ru": "Косметика", "az": "Kosmetika", "en": "Cosmetics"},
            "feature_flags": {"barcodes": true, "variants": true, "tables": false, "appointments": false, "serial_numbers": false, "expiry_dates": true},
            "attributes": [
                {"key": "volume", "label": {"ru": "Объём", "az": "Həcm", "en": "Volume"}, "type": "text"},
                {"key": "shade", "label": {"ru": "Оттенок", "az": "Çalar", "en": "Shade"}, "type": "text"},
                {"key": "batch", "label": {"ru": "Серия / партия", "az": "Partiya", "en": "Batch"}, "type": "text"}
            ],
            "default_categories": [
                {"code": "skincare", "name_i18n": {"ru": "Уход за кожей", "az": "Dəri baxımı", "en": "Skincare"}},
                {"code": "makeup", "name_i18n": {"ru": "Макияж", "az": "Makiyaj", "en": "Makeup"}}
            ]
        },
        {
            "code": "auto_parts",
            "recommended_mode": "retail",
            "enabled_modes": ["retail"],
            "labels": {"ru": "Автозапчасти", "az": "Avto ehtiyat hissələri", "en": "Auto Parts"},
            "feature_flags": {"barcodes": true, "variants": true, "tables": false, "appointments": false, "serial_numbers": false, "expiry_dates": false},
            "attributes": [
                {"key": "oem_code", "label": {"ru": "OEM-код", "az": "OEM kodu", "en": "OEM Code"}, "type": "text"},
                {"key": "brand", "label": {"ru": "Бренд", "az": "Brend", "en": "Brand"}, "type": "text"},
                {"key": "fitment", "label": {"ru": "Совместимость", "az": "Uyğunluq", "en": "Fitment"}, "type": "text"}
            ],
            "default_categories": [
                {"code": "auto_parts", "name_i18n": {"ru": "Запчасти", "az": "Ehtiyat hissələri", "en": "Parts"}},
                {"code": "fluids", "name_i18n": {"ru": "Масла и жидкости", "az": "Yağlar və mayelər", "en": "Fluids"}}
            ]
        },
        {
            "code": "tire_shop",
            "recommended_mode": "hybrid",
            "enabled_modes": ["retail", "services"],
            "labels": {"ru": "Магазин шин и монтаж", "az": "Təkər mağazası və montaj", "en": "Tire Shop"},
            "feature_flags": {"barcodes": true, "variants": true, "tables": false, "appointments": true, "serial_numbers": false, "expiry_dates": false},
            "attributes": [
                {"key": "tire_size", "label": {"ru": "Размер шины", "az": "Təkər ölçüsü", "en": "Tire Size"}, "type": "text"},
                {"key": "season", "label": {"ru": "Сезон", "az": "Mövsüm", "en": "Season"}, "type": "select"},
                {"key": "load_speed_index", "label": {"ru": "Индекс нагрузки/скорости", "az": "Yük/sürət indeksi", "en": "Load/Speed Index"}, "type": "text"}
            ],
            "default_categories": [
                {"code": "tires", "name_i18n": {"ru": "Шины", "az": "Təkərlər", "en": "Tires"}},
                {"code": "tire_services", "name_i18n": {"ru": "Шиномонтаж", "az": "Təkər montajı", "en": "Tire Mounting"}}
            ]
        },
        {
            "code": "cafe",
            "recommended_mode": "restaurant",
            "enabled_modes": ["restaurant"],
            "labels": {"ru": "Кофейня / Кафе", "az": "Kafe / Qəhvəxana", "en": "Cafe"},
            "feature_flags": {"barcodes": false, "variants": true, "tables": true, "appointments": false, "serial_numbers": false, "expiry_dates": false},
            "attributes": [
                {"key": "volume_ml", "label": {"ru": "Объём (мл)", "az": "Həcm (ml)", "en": "Volume (ml)"}, "type": "select"},
                {"key": "milk_type", "label": {"ru": "Молоко", "az": "Süd növü", "en": "Milk"}, "type": "select"}
            ],
            "default_categories": [
                {"code": "coffee", "name_i18n": {"ru": "Кофе и чай", "az": "Qəhvə və çay", "en": "Coffee & Tea"}},
                {"code": "pastry", "name_i18n": {"ru": "Выпечка", "az": "Şirniyyat", "en": "Pastry"}}
            ]
        },
        {
            "code": "restaurant",
            "recommended_mode": "restaurant",
            "enabled_modes": ["restaurant"],
            "labels": {"ru": "Ресторан", "az": "Restoran", "en": "Restaurant"},
            "feature_flags": {"barcodes": false, "variants": true, "tables": true, "appointments": true, "serial_numbers": false, "expiry_dates": false},
            "attributes": [
                {"key": "kitchen_station", "label": {"ru": "Цех кухни", "az": "Mətbəx bölməsi", "en": "Kitchen Station"}, "type": "select"},
                {"key": "modifiers", "label": {"ru": "Модификаторы", "az": "Modifikatorlar", "en": "Modifiers"}, "type": "text"}
            ],
            "default_categories": [
                {"code": "mains", "name_i18n": {"ru": "Горячие блюда", "az": "İsti yeməklər", "en": "Mains"}},
                {"code": "drinks", "name_i18n": {"ru": "Напитки", "az": "İçkilər", "en": "Drinks"}}
            ]
        },
        {
            "code": "doner_fast_casual",
            "recommended_mode": "restaurant",
            "enabled_modes": ["restaurant"],
            "labels": {"ru": "Донерная / Фаст-кэжуал", "az": "Dönərxana / Fast-casual", "en": "Döner & Fast-Casual"},
            "feature_flags": {"barcodes": false, "variants": true, "tables": true, "quick_counter": true, "kds": true, "skewer_yield": true, "allow_recipe_shortfall": true, "appointments": false, "serial_numbers": false, "expiry_dates": false},
            "attributes": [
                {"key": "kitchen_station", "label": {"ru": "Цех кухни", "az": "Mətbəx bölməsi", "en": "Kitchen Station"}, "type": "select"},
                {"key": "modifiers", "label": {"ru": "Модификаторы", "az": "Modifikatorlar", "en": "Modifiers"}, "type": "text"}
            ],
            "default_categories": [
                {"code": "doner", "name_i18n": {"ru": "Донеры", "az": "Dönərlər", "en": "Döner"}},
                {"code": "sides", "name_i18n": {"ru": "Закуски и супы", "az": "Qəlyanaltı və şorbalar", "en": "Sides & Soups"}},
                {"code": "drinks", "name_i18n": {"ru": "Напитки", "az": "İçkilər", "en": "Drinks"}}
            ]
        },
        {
            "code": "beauty_salon",
            "recommended_mode": "hybrid",
            "enabled_modes": ["services", "retail"],
            "labels": {"ru": "Салон красоты", "az": "Gözəllik salonu", "en": "Beauty Salon"},
            "feature_flags": {"barcodes": true, "variants": false, "tables": false, "appointments": true, "serial_numbers": false, "expiry_dates": true},
            "attributes": [
                {"key": "duration_min", "label": {"ru": "Длительность (мин.)", "az": "Müddət (dəq.)", "en": "Duration (min)"}, "type": "number"},
                {"key": "specialist", "label": {"ru": "Мастер", "az": "Usta", "en": "Specialist"}, "type": "text"}
            ],
            "default_categories": [
                {"code": "salon_services", "name_i18n": {"ru": "Процедуры", "az": "Prosedurlar", "en": "Treatments"}},
                {"code": "care_products", "name_i18n": {"ru": "Косметика на продажу", "az": "Satış kosmetikası", "en": "Care Retail"}}
            ]
        },
        {
            "code": "repair_service",
            "recommended_mode": "services",
            "enabled_modes": ["services", "retail"],
            "labels": {"ru": "Сервис и ремонт", "az": "Təmir və servis", "en": "Repair Service"},
            "feature_flags": {"barcodes": true, "variants": false, "tables": false, "appointments": true, "serial_numbers": true, "expiry_dates": false},
            "attributes": [
                {"key": "device_model", "label": {"ru": "Модель устройства", "az": "Cihaz modeli", "en": "Device Model"}, "type": "text"},
                {"key": "serial_number", "label": {"ru": "Серийный номер", "az": "Seriya nömrəsi", "en": "Serial Number"}, "type": "text"},
                {"key": "duration_min", "label": {"ru": "Нормо-часы (мин.)", "az": "Müddət (dəq.)", "en": "Duration (min)"}, "type": "number"}
            ],
            "default_categories": [
                {"code": "diagnostics", "name_i18n": {"ru": "Диагностика и ремонт", "az": "Diaqnostika və təmir", "en": "Diagnostics & Repair"}},
                {"code": "spare_parts", "name_i18n": {"ru": "Комплектующие", "az": "Ehtiyat hissələri", "en": "Spare Parts"}}
            ]
        }
    ])
}

pub fn find_template(code: &str) -> Option<Value> {
    industry_templates().as_array().and_then(|arr| {
        arr.iter()
            .find(|t| t.get("code").and_then(|v| v.as_str()) == Some(code))
            .cloned()
    })
}

pub fn template_labels(code: &str) -> Value {
    find_template(code)
        .and_then(|t| t.get("labels").cloned())
        .unwrap_or_else(|| json!({"ru": code, "az": code, "en": code}))
}

pub async fn templates(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    let _ = state.require_user(&headers).await?;
    Ok(Json(json!({
        "modes": business_modes(),
        "templates": industry_templates(),
    })))
}

async fn ensure_branch_profile(state: &AppState, branch_id: Uuid) -> AppResult<Uuid> {
    if let Some(id) =
        sqlx::query_scalar::<_, Uuid>("SELECT id FROM mise_business_profiles WHERE branch_id = $1")
            .bind(branch_id)
            .fetch_optional(&state.pool)
            .await?
    {
        return Ok(id);
    }
    let (org_id, comp_id): (Uuid, Uuid) =
        sqlx::query_as("SELECT organization_id, company_id FROM mise_branches WHERE id = $1")
            .bind(branch_id)
            .fetch_one(&state.pool)
            .await?;
    let tmpl = find_template("general_store").unwrap();
    let now = Utc::now();
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO mise_business_profiles
         (id, created_at, updated_at, organization_id, company_id, branch_id, mode, enabled_modes, template_code, feature_flags, catalog_attribute_schema, receipt_settings, updated_by_id)
         VALUES ($1, $2, $2, $3, $4, $5, 'retail', '[\"retail\"]'::jsonb, 'general_store', $6, $7, '{}'::jsonb, NULL)
         ON CONFLICT (branch_id) DO NOTHING",
    )
    .bind(id)
    .bind(now)
    .bind(org_id)
    .bind(comp_id)
    .bind(branch_id)
    .bind(tmpl.get("feature_flags").cloned().unwrap_or_else(|| json!({})))
    .bind(tmpl.get("attributes").cloned().unwrap_or_else(|| json!([])))
    .execute(&state.pool)
    .await?;
    sqlx::query_scalar("SELECT id FROM mise_business_profiles WHERE branch_id = $1")
        .bind(branch_id)
        .fetch_one(&state.pool)
        .await
        .map_err(Into::into)
}

#[allow(clippy::type_complexity)]
pub async fn fetch_branch_profile_dto(state: &AppState, branch_id: Uuid) -> AppResult<Value> {
    let _ = ensure_branch_profile(state, branch_id).await?;
    let r: (
        Uuid,
        Uuid,
        Uuid,
        Uuid,
        String,
        String,
        Value,
        String,
        Value,
        Value,
        Value,
        Option<String>,
        DateTime<Utc>,
    ) = sqlx::query_as(
        "SELECT p.id, p.organization_id, p.company_id, p.branch_id, b.name,
                p.mode, p.enabled_modes, p.template_code, p.feature_flags,
                p.catalog_attribute_schema, p.receipt_settings, u.email, p.updated_at
         FROM mise_business_profiles p
         JOIN mise_branches b ON b.id = p.branch_id
         LEFT JOIN mise_users u ON u.id = p.updated_by_id
         WHERE p.branch_id = $1",
    )
    .bind(branch_id)
    .fetch_one(&state.pool)
    .await?;
    Ok(json!({
        "id": r.0,
        "organization": r.1,
        "company": r.2,
        "branch": r.3,
        "branch_name": r.4,
        "mode": r.5,
        "enabled_modes": r.6,
        "template_code": r.7,
        "template_labels": template_labels(&r.7),
        "feature_flags": r.8,
        "catalog_attribute_schema": r.9,
        "receipt_settings": r.10,
        "updated_by_email": r.11,
        "updated_at": r.12,
    }))
}

pub async fn branch_profile_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(branch_id): Path<String>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let bid = parse_uuid_param(&branch_id, "branch_id")?;
    let scope = assert_branch_access(&state.pool, &user, bid).await?;
    if !user_has_permission(
        &state.pool,
        user.id,
        "profile.view",
        Some(scope.organization_id),
        Some(bid),
    )
    .await?
    {
        return Err(AppError::Forbidden(
            "Missing profile.view permission.".into(),
        ));
    }
    Ok(Json(fetch_branch_profile_dto(&state, bid).await?))
}

pub async fn branch_profile_patch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(branch_id): Path<String>,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let bid = parse_uuid_param(&branch_id, "branch_id")?;
    let scope = assert_branch_access(&state.pool, &user, bid).await?;
    if !user_has_permission(
        &state.pool,
        user.id,
        "profile.manage",
        Some(scope.organization_id),
        Some(bid),
    )
    .await?
    {
        let _ = record_audit_event(
            &state.pool,
            "access.denied",
            "business_profile",
            &bid.to_string(),
            Some(user.id),
            &user.email,
            Some(scope.organization_id),
            Some(scope.company_id),
            Some(bid),
            json!({"reason": "missing_profile_manage_permission"}),
        )
        .await;
        return Err(AppError::Forbidden(
            "You do not have permission to modify business profile settings.".into(),
        ));
    }

    let profile_id = ensure_branch_profile(&state, bid).await?;
    let (mut mode, mut enabled_modes, mut template_code, mut feature_flags, mut schema, mut receipt_settings): (String, Value, String, Value, Value, Value) =
        sqlx::query_as(
            "SELECT mode, enabled_modes, template_code, feature_flags, catalog_attribute_schema, receipt_settings
             FROM mise_business_profiles WHERE id = $1",
        )
        .bind(profile_id)
        .fetch_one(&state.pool)
        .await?;
    let prev_mode = mode.clone();
    let prev_template = template_code.clone();

    let apply_defaults = body
        .get("apply_template_defaults")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    if let Some(m) = body.get("mode").and_then(|v| v.as_str()) {
        if !VALID_MODES.contains(&m) {
            return Err(AppError::field_error("mode", "Invalid business mode."));
        }
    }
    if let Some(em) = body.get("enabled_modes").and_then(|v| v.as_array()) {
        for item in em {
            let s = item.as_str().unwrap_or("");
            if !VALID_SUB_MODES.contains(&s) {
                return Err(AppError::field_error(
                    "enabled_modes",
                    "Each enabled mode must be retail, restaurant, or services.",
                ));
            }
        }
    }
    if let Some(tc) = body.get("template_code").and_then(|v| v.as_str()) {
        if find_template(tc).is_none() {
            return Err(AppError::field_error(
                "template_code",
                "Unknown industry template code.",
            ));
        }
        template_code = tc.to_string();
        if apply_defaults {
            let tmpl = find_template(tc).unwrap();
            mode = body
                .get("mode")
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| {
                    tmpl["recommended_mode"]
                        .as_str()
                        .unwrap_or("retail")
                        .to_string()
                });
            enabled_modes = body
                .get("enabled_modes")
                .cloned()
                .unwrap_or_else(|| tmpl["enabled_modes"].clone());
            let mut flags = tmpl["feature_flags"]
                .as_object()
                .cloned()
                .unwrap_or_default();
            if let Some(extra) = body.get("feature_flags").and_then(|v| v.as_object()) {
                for (k, v) in extra {
                    flags.insert(k.clone(), v.clone());
                }
            }
            feature_flags = Value::Object(flags);
            schema = body
                .get("catalog_attribute_schema")
                .cloned()
                .unwrap_or_else(|| tmpl["attributes"].clone());
        }
    }

    if !apply_defaults {
        if let Some(m) = body.get("mode").and_then(|v| v.as_str()) {
            mode = m.to_string();
        }
        if let Some(em) = body.get("enabled_modes") {
            enabled_modes = em.clone();
        } else if body.get("mode").is_some() {
            let cur_len = enabled_modes.as_array().map(|a| a.len()).unwrap_or(0);
            if mode == "hybrid" && cur_len < 2 {
                enabled_modes = json!(["retail", "services"]);
            } else if mode != "hybrid" {
                enabled_modes = json!([mode]);
            }
        }
        if let Some(extra) = body.get("feature_flags").and_then(|v| v.as_object()) {
            let mut merged = feature_flags.as_object().cloned().unwrap_or_default();
            for (k, v) in extra {
                merged.insert(k.clone(), v.clone());
            }
            feature_flags = Value::Object(merged);
        }
        if let Some(sc) = body.get("catalog_attribute_schema") {
            schema = sc.clone();
        }
    }
    if let Some(rs) = body.get("receipt_settings").and_then(|v| v.as_object()) {
        let mut merged = receipt_settings.as_object().cloned().unwrap_or_default();
        for (k, v) in rs {
            merged.insert(k.clone(), v.clone());
        }
        receipt_settings = Value::Object(merged);
    }

    sqlx::query(
        "UPDATE mise_business_profiles
         SET mode = $1, enabled_modes = $2, template_code = $3, feature_flags = $4,
             catalog_attribute_schema = $5, receipt_settings = $6, updated_by_id = $7, updated_at = $8
         WHERE id = $9",
    )
    .bind(&mode)
    .bind(&enabled_modes)
    .bind(&template_code)
    .bind(&feature_flags)
    .bind(&schema)
    .bind(&receipt_settings)
    .bind(user.id)
    .bind(Utc::now())
    .bind(profile_id)
    .execute(&state.pool)
    .await?;

    let _ = record_audit_event(
        &state.pool,
        "profile.updated",
        "business_profile",
        &profile_id.to_string(),
        Some(user.id),
        &user.email,
        Some(scope.organization_id),
        Some(scope.company_id),
        Some(bid),
        json!({
            "previous_mode": prev_mode,
            "new_mode": mode,
            "previous_template": prev_template,
            "new_template": template_code,
        }),
    )
    .await;

    Ok(Json(fetch_branch_profile_dto(&state, bid).await?))
}

#[derive(Debug, Deserialize)]
pub struct CategoryQuery {
    pub branch_id: Option<String>,
    pub company_id: Option<String>,
}

type CategoryConfigRow = (
    Uuid,
    Uuid,
    Uuid,
    Option<Uuid>,
    String,
    Value,
    String,
    Value,
    i32,
    bool,
    DateTime<Utc>,
    DateTime<Utc>,
);

type CategoryConfigShortRow = (
    Uuid,
    Uuid,
    Uuid,
    Option<Uuid>,
    String,
    Value,
    String,
    Value,
    i32,
    bool,
);

fn map_category_row(r: CategoryConfigRow) -> Value {
    json!({
        "id": r.0,
        "organization": r.1,
        "company": r.2,
        "branch": r.3,
        "code": r.4,
        "name_i18n": r.5,
        "applies_to_mode": r.6,
        "attribute_definitions": r.7,
        "sort_order": r.8,
        "is_active": r.9,
        "created_at": r.10,
        "updated_at": r.11,
    })
}

pub async fn categories_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<CategoryQuery>,
) -> AppResult<Json<Vec<Value>>> {
    let user = state.require_user(&headers).await?;
    let rows: Vec<CategoryConfigRow> = if let Some(ref raw_bid) = q.branch_id {
        let bid = parse_uuid_param(raw_bid, "branch_id")?;
        let scope = assert_branch_access(&state.pool, &user, bid).await?;
        sqlx::query_as(
                "SELECT id, organization_id, company_id, branch_id, code, name_i18n, applies_to_mode, attribute_definitions, sort_order, is_active, created_at, updated_at
                 FROM mise_category_configs
                 WHERE company_id = $1 AND (branch_id = $2 OR branch_id IS NULL)
                 ORDER BY sort_order, code",
            )
            .bind(scope.company_id)
            .bind(bid)
            .fetch_all(&state.pool)
            .await?
    } else if let Some(ref raw_cid) = q.company_id {
        let cid = parse_uuid_param(raw_cid, "company_id")?;
        assert_company_access(&state.pool, &user, cid).await?;
        sqlx::query_as(
                "SELECT id, organization_id, company_id, branch_id, code, name_i18n, applies_to_mode, attribute_definitions, sort_order, is_active, created_at, updated_at
                 FROM mise_category_configs WHERE company_id = $1 ORDER BY sort_order, code",
            )
            .bind(cid)
            .fetch_all(&state.pool)
            .await?
    } else {
        let branch_ids = get_accessible_branch_ids(&state.pool, user.id, None, None).await?;
        if branch_ids.is_empty() {
            vec![]
        } else {
            let comp_ids: Vec<Uuid> = sqlx::query_scalar(
                "SELECT DISTINCT company_id FROM mise_branches WHERE id = ANY($1)",
            )
            .bind(&branch_ids)
            .fetch_all(&state.pool)
            .await?;
            sqlx::query_as(
                    "SELECT id, organization_id, company_id, branch_id, code, name_i18n, applies_to_mode, attribute_definitions, sort_order, is_active, created_at, updated_at
                     FROM mise_category_configs
                     WHERE company_id = ANY($1) AND (branch_id = ANY($2) OR branch_id IS NULL)
                     ORDER BY sort_order, code",
                )
                .bind(&comp_ids)
                .bind(&branch_ids)
                .fetch_all(&state.pool)
                .await?
        }
    };
    Ok(Json(rows.into_iter().map(map_category_row).collect()))
}

fn validate_name_i18n(val: Option<&Value>) -> AppResult<Value> {
    let Some(obj) = val.and_then(|v| v.as_object()) else {
        return Err(AppError::field_error(
            "name_i18n",
            "Provide at least one localized name (ru, az, or en).",
        ));
    };
    let has_non_empty = obj
        .values()
        .any(|v| v.as_str().map(|s| !s.trim().is_empty()).unwrap_or(false));
    if !has_non_empty {
        return Err(AppError::field_error(
            "name_i18n",
            "Provide at least one localized name (ru, az, or en).",
        ));
    }
    Ok(Value::Object(obj.clone()))
}

pub async fn categories_create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> AppResult<(StatusCode, Json<Value>)> {
    let user = state.require_user(&headers).await?;
    let raw_bid = body.get("branch").and_then(|v| v.as_str()).ok_or_else(|| {
        AppError::Forbidden("A branch must be specified when creating a category.".into())
    })?;
    let bid = parse_uuid_param(raw_bid, "branch")?;
    let scope = assert_branch_access(&state.pool, &user, bid).await?;
    if !user_has_permission(
        &state.pool,
        user.id,
        "category.manage",
        Some(scope.organization_id),
        Some(bid),
    )
    .await?
    {
        let _ = record_audit_event(
            &state.pool,
            "access.denied",
            "category_config",
            "",
            Some(user.id),
            &user.email,
            Some(scope.organization_id),
            Some(scope.company_id),
            Some(bid),
            json!({"reason": "missing_category_manage_permission"}),
        )
        .await;
        return Err(AppError::Forbidden(
            "You do not have permission to manage categories.".into(),
        ));
    }

    let code = body
        .get("code")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if code.is_empty() {
        return Err(AppError::field_error("code", "This field is required."));
    }
    let name_i18n = validate_name_i18n(body.get("name_i18n"))?;
    let applies_to_mode = body
        .get("applies_to_mode")
        .and_then(|v| v.as_str())
        .unwrap_or("retail")
        .to_string();
    let attrs = body
        .get("attribute_definitions")
        .cloned()
        .unwrap_or_else(|| json!([]));
    let sort_order = body.get("sort_order").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
    let is_active = body
        .get("is_active")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let id = Uuid::new_v4();
    let now = Utc::now();

    sqlx::query(
        "INSERT INTO mise_category_configs
         (id, created_at, updated_at, organization_id, company_id, branch_id, code, name_i18n, applies_to_mode, attribute_definitions, sort_order, is_active)
         VALUES ($1, $2, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
    )
    .bind(id)
    .bind(now)
    .bind(scope.organization_id)
    .bind(scope.company_id)
    .bind(bid)
    .bind(&code)
    .bind(&name_i18n)
    .bind(&applies_to_mode)
    .bind(&attrs)
    .bind(sort_order)
    .bind(is_active)
    .execute(&state.pool)
    .await?;

    let _ = record_audit_event(
        &state.pool,
        "category.created",
        "category_config",
        &id.to_string(),
        Some(user.id),
        &user.email,
        Some(scope.organization_id),
        Some(scope.company_id),
        Some(bid),
        json!({"code": code, "applies_to_mode": applies_to_mode}),
    )
    .await;

    Ok((
        StatusCode::CREATED,
        Json(json!({
            "id": id, "organization": scope.organization_id, "company": scope.company_id, "branch": bid,
            "code": code, "name_i18n": name_i18n, "applies_to_mode": applies_to_mode,
            "attribute_definitions": attrs, "sort_order": sort_order, "is_active": is_active,
            "created_at": now, "updated_at": now,
        })),
    ))
}

async fn load_manageable_category(
    state: &AppState,
    user: &mise_core::auth::AuthUser,
    category_id: Uuid,
) -> AppResult<CategoryConfigShortRow> {
    let row: Option<CategoryConfigShortRow> =
        sqlx::query_as(
            "SELECT id, organization_id, company_id, branch_id, code, name_i18n, applies_to_mode, attribute_definitions, sort_order, is_active
             FROM mise_category_configs WHERE id = $1",
        )
        .bind(category_id)
        .fetch_optional(&state.pool)
        .await?;
    let Some(cat) = row else {
        return Err(AppError::NotFound("Category not found.".into()));
    };
    let allowed = if let Some(bid) = cat.3 {
        assert_branch_access(&state.pool, user, bid).await?;
        user_has_permission(
            &state.pool,
            user.id,
            "category.manage",
            Some(cat.1),
            Some(bid),
        )
        .await?
    } else {
        assert_company_access(&state.pool, user, cat.2).await?;
        user_has_permission(&state.pool, user.id, "category.manage", Some(cat.1), None).await?
    };
    if !allowed {
        return Err(AppError::Forbidden(
            "You do not have permission to modify this category.".into(),
        ));
    }
    Ok(cat)
}

pub async fn categories_patch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(category_id): Path<String>,
    Json(body): Json<Value>,
) -> AppResult<Json<Value>> {
    let user = state.require_user(&headers).await?;
    let cid = parse_uuid_param(&category_id, "category_id")?;
    let (
        id,
        org_id,
        comp_id,
        branch_id,
        mut code,
        mut name_i18n,
        mut mode,
        mut attrs,
        mut sort_order,
        mut is_active,
    ) = load_manageable_category(&state, &user, cid).await?;
    if let Some(v) = body.get("code").and_then(|v| v.as_str()) {
        code = v.trim().to_string();
    }
    if body.get("name_i18n").is_some() {
        name_i18n = validate_name_i18n(body.get("name_i18n"))?;
    }
    if let Some(v) = body.get("applies_to_mode").and_then(|v| v.as_str()) {
        mode = v.to_string();
    }
    if let Some(v) = body.get("attribute_definitions") {
        attrs = v.clone();
    }
    if let Some(v) = body.get("sort_order").and_then(|v| v.as_i64()) {
        sort_order = v as i32;
    }
    if let Some(v) = body.get("is_active").and_then(|v| v.as_bool()) {
        is_active = v;
    }
    sqlx::query(
        "UPDATE mise_category_configs
         SET code = $1, name_i18n = $2, applies_to_mode = $3, attribute_definitions = $4,
             sort_order = $5, is_active = $6, updated_at = $7
         WHERE id = $8",
    )
    .bind(&code)
    .bind(&name_i18n)
    .bind(&mode)
    .bind(&attrs)
    .bind(sort_order)
    .bind(is_active)
    .bind(Utc::now())
    .bind(id)
    .execute(&state.pool)
    .await?;

    let _ = record_audit_event(
        &state.pool,
        "category.updated",
        "category_config",
        &id.to_string(),
        Some(user.id),
        &user.email,
        Some(org_id),
        Some(comp_id),
        branch_id,
        json!({"code": code}),
    )
    .await;

    let (created_at, updated_at): (DateTime<Utc>, DateTime<Utc>) =
        sqlx::query_as("SELECT created_at, updated_at FROM mise_category_configs WHERE id = $1")
            .bind(id)
            .fetch_one(&state.pool)
            .await?;
    Ok(Json(map_category_row((
        id, org_id, comp_id, branch_id, code, name_i18n, mode, attrs, sort_order, is_active,
        created_at, updated_at,
    ))))
}

pub async fn categories_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(category_id): Path<String>,
) -> AppResult<StatusCode> {
    let user = state.require_user(&headers).await?;
    let cid = parse_uuid_param(&category_id, "category_id")?;
    let (id, org_id, comp_id, branch_id, code, ..) =
        load_manageable_category(&state, &user, cid).await?;
    sqlx::query("DELETE FROM mise_category_configs WHERE id = $1")
        .bind(id)
        .execute(&state.pool)
        .await?;
    let _ = record_audit_event(
        &state.pool,
        "category.deleted",
        "category_config",
        &id.to_string(),
        Some(user.id),
        &user.email,
        Some(org_id),
        Some(comp_id),
        branch_id,
        json!({"code": code}),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}
