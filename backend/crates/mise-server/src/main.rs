#![recursion_limit = "512"]

use axum::extract::{Request, State};
use axum::http::{header, HeaderValue, Method, StatusCode, Uri};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use mise_core::db::create_pool;
use mise_core::AppConfig;
use mise_modules::state::AppState;
use mise_modules::{
    accounts, ai_gateway, audit, catalog, intelligence, inventory, pos, profiles, purchasing, rbac,
    restaurant, tenancy, terminal_auth,
};
use serde_json::{json, Value};
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::trace::TraceLayer;
use tracing_subscriber::EnvFilter;

async fn health(State(state): State<AppState>) -> Response {
    let ok = sqlx::query_scalar::<_, i32>("SELECT 1")
        .fetch_one(&state.pool)
        .await
        .is_ok();
    let (code, overall, db_status) = if ok {
        (StatusCode::OK, "ok", "ok")
    } else {
        (StatusCode::SERVICE_UNAVAILABLE, "degraded", "error")
    };
    (
        code,
        Json(json!({
            "status": overall,
            "service": "mise-rust-backend",
            "database": db_status,
            "odoo_dependency": false,
            "version": "0.5.0",
        })),
    )
        .into_response()
}

async fn ready(State(state): State<AppState>) -> Response {
    let tables_ok = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM information_schema.tables
         WHERE table_schema = 'public' AND table_name IN ('mise_users', 'mise_organizations', 'mise_products', 'mise_stock_balances')",
    )
    .fetch_one(&state.pool)
    .await
    .map(|c| c == 4)
    .unwrap_or(false);
    if tables_ok {
        (
            StatusCode::OK,
            Json(json!({ "status": "ready", "schema": "ok", "odoo_dependency": false })),
        )
            .into_response()
    } else {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "status": "not_ready", "schema": "missing", "odoo_dependency": false })),
        )
            .into_response()
    }
}

fn openapi_spec() -> Value {
    json!({
        "openapi": "3.1.0",
        "info": {
            "title": "Mise ERP Core API (Rust)",
            "version": "0.5.0",
            "description": "Independent multi-tenant ERP/POS core built with Rust, Axum, Tokio, SQLx, and PostgreSQL 16. Zero Odoo runtime dependency."
        },
        "servers": [{ "url": "/" }],
        "components": {
            "securitySchemes": {
                "bearerAuth": { "type": "http", "scheme": "bearer", "bearerFormat": "JWT" }
            }
        },
        "security": [{ "bearerAuth": [] }],
        "paths": {
            "/api/v1/health/": { "get": { "summary": "Health check", "security": [] } },
            "/api/v1/ready/": { "get": { "summary": "Readiness check (schema)", "security": [] } },
            "/api/v1/auth/login/": { "post": { "summary": "Login and issue JWT pair", "security": [] } },
            "/api/v1/auth/refresh/": { "post": { "summary": "Rotate refresh token", "security": [] } },
            "/api/v1/auth/logout/": { "post": { "summary": "Blacklist refresh token" } },
            "/api/v1/auth/me/": { "get": { "summary": "Current user & memberships" }, "patch": { "summary": "Update profile settings" } },
            "/api/v1/auth/change-password/": { "post": { "summary": "Change password" } },
            "/api/v1/tenancy/context/": { "get": { "summary": "Accessible orgs, companies, branches, memberships" } },
            "/api/v1/tenancy/organizations/": { "get": { "summary": "List organizations" } },
            "/api/v1/tenancy/companies/": { "get": { "summary": "List companies" } },
            "/api/v1/tenancy/branches/": { "get": { "summary": "List branches" } },
            "/api/v1/tenancy/branches/{branch_id}/": { "get": { "summary": "Branch detail" } },
            "/api/v1/tenancy/warehouses/": { "get": { "summary": "List warehouses" } },
            "/api/v1/profiles/templates/": { "get": { "summary": "4 business modes & 11 industry templates" } },
            "/api/v1/profiles/branches/{branch_id}/": { "get": { "summary": "Get branch profile" }, "patch": { "summary": "Update branch profile" } },
            "/api/v1/profiles/categories/": { "get": { "summary": "List category configs" }, "post": { "summary": "Create category config" } },
            "/api/v1/profiles/categories/{category_id}/": { "patch": { "summary": "Update category config" }, "delete": { "summary": "Delete category config" } },
            "/api/v1/rbac/roles/": { "get": { "summary": "List system roles" } },
            "/api/v1/rbac/memberships/": { "get": { "summary": "List memberships" } },
            "/api/v1/dashboard/summary/": { "get": { "summary": "Real DB dashboard summary" } },
            "/api/v1/finance/metrics/": { "get": { "summary": "Finance metrics (cost/margin/profit gated)" } },
            "/api/v1/admin/settings/": { "get": { "summary": "Get org settings" }, "patch": { "summary": "Update org settings" } },
            "/api/v1/audit/logs/": { "get": { "summary": "Tenant-scoped audit logs" } },
            "/api/v1/catalog/product-types/": { "get": { "summary": "List product types" } },
            "/api/v1/catalog/uoms/": { "get": {}, "post": {} },
            "/api/v1/catalog/uoms/{id}/": { "get": {}, "patch": {}, "delete": {} },
            "/api/v1/catalog/uom-conversions/": { "get": {}, "post": {} },
            "/api/v1/catalog/brands/": { "get": {}, "post": {} },
            "/api/v1/catalog/brands/{id}/": { "get": {}, "patch": {}, "delete": {} },
            "/api/v1/catalog/categories/": { "get": {}, "post": {} },
            "/api/v1/catalog/categories/{id}/": { "get": {}, "patch": {}, "delete": {} },
            "/api/v1/catalog/attributes/": { "get": {}, "post": {} },
            "/api/v1/catalog/attributes/{id}/": { "get": {}, "patch": {}, "delete": {} },
            "/api/v1/catalog/price-lists/": { "get": {}, "post": {} },
            "/api/v1/catalog/price-lists/{id}/": { "get": {}, "patch": {}, "delete": {} },
            "/api/v1/catalog/price-lists/{price_list_id}/items/": { "get": {}, "post": {} },
            "/api/v1/catalog/products/": { "get": { "summary": "Paginated products (branch_id MAIN stock + low_stock)" }, "post": {} },
            "/api/v1/catalog/variants/search/": { "get": { "summary": "Paginated variant search with barcodes (no N+1)" } },
            "/api/v1/catalog/products/bulk-update/": { "post": {} },
            "/api/v1/catalog/products/{id}/": { "get": {}, "patch": {}, "delete": {} },
            "/api/v1/catalog/products/{product_id}/variants/": { "get": {}, "post": {} },
            "/api/v1/catalog/products/{product_id}/barcodes/": { "post": {} },
            "/api/v1/catalog/products/{product_id}/images/": { "post": {} },
            "/api/v1/catalog/products/{product_id}/attributes/": { "post": {} },
            "/api/v1/inventory/locations/": { "get": {} },
            "/api/v1/inventory/balances/": { "get": {} },
            "/api/v1/inventory/batches/": { "get": {} },
            "/api/v1/inventory/movements/": { "get": {} },
            "/api/v1/inventory/movements/{id}/": { "get": {}, "patch": { "summary": "409 immutable" }, "delete": { "summary": "409 immutable" } },
            "/api/v1/inventory/receive/": { "post": {} },
            "/api/v1/inventory/issue/": { "post": { "summary": "FIFO issue" } },
            "/api/v1/inventory/reservations/": { "get": {}, "post": {} },
            "/api/v1/inventory/reservations/{id}/release/": { "post": {} },
            "/api/v1/inventory/transfers/": { "get": {}, "post": {} },
            "/api/v1/inventory/transfers/{id}/post/": { "post": {} },
            "/api/v1/inventory/transfers/{id}/receive/": { "post": {} },
            "/api/v1/inventory/adjustments/": { "get": {}, "post": {} },
            "/api/v1/inventory/adjustments/{id}/post/": { "post": {} },
            "/api/v1/inventory/counts/snapshot/": { "post": { "summary": "Capture immutable pre-count server snapshot" } },
            "/api/v1/inventory/counts/snapshots/": { "get": { "summary": "List count snapshots" } },
            "/api/v1/inventory/counts/snapshots/{id}/": { "get": { "summary": "Count snapshot detail" } },
            "/api/v1/inventory/counts/": { "get": {}, "post": { "summary": "Create count draft bound to server snapshot_id (no client counted_at)" } },
            "/api/v1/inventory/counts/{id}/post/": { "post": {} },
            "/api/v1/inventory/rebuild-balances/": { "post": {} },
            "/api/v1/purchasing/suppliers/": { "get": {}, "post": {} },
            "/api/v1/purchasing/suppliers/{id}/": { "get": {}, "patch": {} },
            "/api/v1/purchasing/suppliers/{supplier_id}/contacts/": { "post": {} },
            "/api/v1/purchasing/purchase-orders/": { "get": {}, "post": {} },
            "/api/v1/purchasing/purchase-orders/{id}/": { "get": {} },
            "/api/v1/purchasing/goods-receipts/": { "get": {}, "post": {} },
            "/api/v1/purchasing/goods-receipts/{id}/post/": { "post": {} },
            "/api/v1/purchasing/price-history/": { "get": {} },
            "/api/v1/pos/registers/": { "get": { "summary": "List POS registers" }, "post": { "summary": "Create POS register" } },
            "/api/v1/pos/catalog/": { "get": { "summary": "POS catalog search with live availability (no costs)" } },
            "/api/v1/pos/shifts/": { "get": {} },
            "/api/v1/pos/shifts/active/": { "get": {} },
            "/api/v1/pos/shifts/open/": { "post": {} },
            "/api/v1/pos/shifts/{id}/": { "get": {} },
            "/api/v1/pos/shifts/{id}/close/": { "post": {} },
            "/api/v1/pos/sales/": { "get": {}, "post": { "summary": "Create draft sale with reservations" } },
            "/api/v1/pos/sales/by-key/{key}/": { "get": { "summary": "Reconcile sale by idempotency key" } },
            "/api/v1/pos/sales/{id}/": { "get": {} },
            "/api/v1/pos/sales/{id}/lines/": { "patch": {} },
            "/api/v1/pos/sales/{id}/payments/": { "post": { "summary": "Add simulated cash/card payment" } },
            "/api/v1/pos/sales/{id}/complete/": { "post": { "summary": "Atomically complete sale + FIFO issue + audit" } },
            "/api/v1/pos/sales/{id}/cancel/": { "post": { "summary": "Cancel sale, release reservations & reverse partial payments" } },
            "/api/v1/pos/sales/{id}/refund/": { "post": { "summary": "Create/complete refund against original FIFO allocations" } },
            "/api/v1/pos/refunds/": { "get": {} },
            "/api/v1/pos/refunds/{id}/": { "get": {} },
            "/api/v1/pos/refunds/{id}/approve/": { "post": { "summary": "Approve pending refund (requires pos.refund.approve)" } },
            "/api/v1/pos/refunds/{id}/reject/": { "post": {} },
            "/api/v1/pos/analytics/": { "get": { "summary": "Branch POS analytics (finance.view_reports gated)" } },
            "/api/v1/terminal/devices/pair/": { "post": { "summary": "Pair terminal device for PIN switching" } },
            "/api/v1/terminal/pin-switch/": { "post": { "summary": "1-sec staff switch via PIN", "security": [] } },
            "/api/v1/terminal/manager-override/": { "post": { "summary": "60s HMAC manager override token" } },
            "/api/v1/terminal/events/ticket/": { "post": { "summary": "Issue 30s single-use SSE ticket" } },
            "/api/v1/terminal/events/": { "get": { "summary": "Branch live SSE stream", "security": [] } },
            "/api/v1/terminal/upsell/": { "get": { "summary": "1-tap upsell suggestions" } },
            "/api/v1/restaurant/tables/": { "get": { "summary": "Dining zones & tables with live status" }, "post": {} },
            "/api/v1/restaurant/zones/": { "post": {} },
            "/api/v1/restaurant/modifier-groups/": { "get": {} },
            "/api/v1/restaurant/recipes/": { "get": {}, "post": {} },
            "/api/v1/restaurant/skewers/": { "get": {} },
            "/api/v1/restaurant/skewers/candidates/": { "get": {} },
            "/api/v1/restaurant/skewers/mount/": { "post": {} },
            "/api/v1/restaurant/skewers/{id}/close/": { "post": {} },
            "/api/v1/restaurant/orders/": { "get": {}, "post": {} },
            "/api/v1/restaurant/orders/{id}/": { "get": {} },
            "/api/v1/restaurant/orders/{id}/lines/": { "post": {} },
            "/api/v1/restaurant/orders/{id}/send-to-kitchen/": { "post": {} },
            "/api/v1/restaurant/orders/{id}/lines/{line_id}/void/": { "post": {} },
            "/api/v1/restaurant/orders/{id}/checkout/": { "post": {} },
            "/api/v1/kds/tickets/": { "get": { "summary": "Kitchen tickets (zero prices/costs)" } },
            "/api/v1/kds/lines/{line_id}/status/": { "post": {} },
            "/api/v1/intelligence/alerts/": { "get": {} },
            "/api/v1/intelligence/menu-matrix/": { "get": {} },
            "/api/v1/intelligence/procurement-forecast/": { "get": {} },
            "/api/v1/ai/status/": { "get": {} },
            "/api/v1/ai/voice-order/": { "post": {} },
            "/api/v1/ai/scan-invoice/": { "post": {} },
            "/api/v1/ai/owner-copilot/": { "post": {} }
        }
    })
}

async fn schema_json() -> Json<Value> {
    Json(openapi_spec())
}

async fn docs_html() -> Html<&'static str> {
    Html(
        r#"<!doctype html><html><head><meta charset="utf-8"><title>Mise API Docs</title>
<link rel="stylesheet" href="https://unpkg.com/swagger-ui-dist@5/swagger-ui.css"></head>
<body><div id="swagger-ui"></div>
<script src="https://unpkg.com/swagger-ui-dist@5/swagger-ui-bundle.js"></script>
<script>SwaggerUIBundle({ url: '/api/schema/', dom_id: '#swagger-ui' });</script></body></html>"#,
    )
}

/// Normalize `/api/...` paths without trailing slash to include `/` before Axum routing (avoids 307 redirects on POST).
async fn ensure_trailing_slash(mut req: Request, next: Next) -> Response {
    let path = req.uri().path();
    if path.starts_with("/api/") && !path.ends_with('/') {
        let new_path_and_query = match req.uri().query() {
            Some(q) => format!("{path}/?{q}"),
            None => format!("{path}/"),
        };
        if let Ok(new_uri) = new_path_and_query.parse::<Uri>() {
            *req.uri_mut() = new_uri;
        }
    }
    next.run(req).await
}

fn build_router(state: AppState) -> Router {
    let allowed_origins: Vec<HeaderValue> = state
        .config
        .cors_origins
        .iter()
        .filter_map(|o| HeaderValue::from_str(o).ok())
        .collect();
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::list(allowed_origins))
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PATCH,
            Method::PUT,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers([header::AUTHORIZATION, header::CONTENT_TYPE, header::ACCEPT])
        .allow_credentials(true);

    let api = Router::new()
        .route("/health/", get(health))
        .route("/ready/", get(ready))
        // Auth
        .route("/auth/login/", post(accounts::login))
        .route("/auth/refresh/", post(accounts::refresh))
        .route("/auth/logout/", post(accounts::logout))
        .route("/auth/me/", get(accounts::me_get).patch(accounts::me_patch))
        .route("/auth/change-password/", post(accounts::change_password))
        // Tenancy
        .route("/tenancy/context/", get(tenancy::context))
        .route("/tenancy/organizations/", get(tenancy::organizations))
        .route("/tenancy/companies/", get(tenancy::companies))
        .route("/tenancy/branches/", get(tenancy::branches))
        .route(
            "/tenancy/branches/{branch_id}/",
            get(tenancy::branch_detail),
        )
        .route("/tenancy/warehouses/", get(tenancy::warehouses))
        // Profiles
        .route("/profiles/templates/", get(profiles::templates))
        .route(
            "/profiles/branches/{branch_id}/",
            get(profiles::branch_profile_get).patch(profiles::branch_profile_patch),
        )
        .route(
            "/profiles/categories/",
            get(profiles::categories_list).post(profiles::categories_create),
        )
        .route(
            "/profiles/categories/{category_id}/",
            patch(profiles::categories_patch).delete(profiles::categories_delete),
        )
        // RBAC, Dashboard, Finance, Admin
        .route("/rbac/roles/", get(rbac::roles_list))
        .route("/rbac/memberships/", get(rbac::memberships_list))
        .route("/dashboard/summary/", get(rbac::dashboard_summary))
        .route("/finance/metrics/", get(rbac::finance_metrics))
        .route(
            "/admin/settings/",
            get(rbac::admin_settings_get).patch(rbac::admin_settings_patch),
        )
        // Audit
        .route("/audit/logs/", get(audit::logs))
        // Catalog
        .route("/catalog/product-types/", get(catalog::product_types))
        .route(
            "/catalog/uoms/",
            get(catalog::uoms_list).post(catalog::uoms_create),
        )
        .route(
            "/catalog/uoms/{id}/",
            get(catalog::uoms_get)
                .patch(catalog::uoms_patch)
                .delete(catalog::uoms_delete),
        )
        .route(
            "/catalog/uom-conversions/",
            get(catalog::uom_conversions_list).post(catalog::uom_conversions_create),
        )
        .route(
            "/catalog/brands/",
            get(catalog::brands_list).post(catalog::brands_create),
        )
        .route(
            "/catalog/brands/{id}/",
            get(catalog::brands_get)
                .patch(catalog::brands_patch)
                .delete(catalog::brands_delete),
        )
        .route(
            "/catalog/categories/",
            get(catalog::categories_list).post(catalog::categories_create),
        )
        .route(
            "/catalog/categories/{id}/",
            get(catalog::categories_get)
                .patch(catalog::categories_patch)
                .delete(catalog::categories_delete),
        )
        .route(
            "/catalog/attributes/",
            get(catalog::attributes_list).post(catalog::attributes_create),
        )
        .route(
            "/catalog/attributes/{id}/",
            get(catalog::attributes_get)
                .patch(catalog::attributes_patch)
                .delete(catalog::attributes_delete),
        )
        .route(
            "/catalog/price-lists/",
            get(catalog::price_lists_list).post(catalog::price_lists_create),
        )
        .route(
            "/catalog/price-lists/{id}/",
            get(catalog::price_lists_get)
                .patch(catalog::price_lists_patch)
                .delete(catalog::price_lists_delete),
        )
        .route(
            "/catalog/price-lists/{price_list_id}/items/",
            get(catalog::price_list_items_list).post(catalog::price_list_items_create),
        )
        .route(
            "/catalog/products/",
            get(catalog::products_list).post(catalog::products_create),
        )
        .route("/catalog/variants/search/", get(catalog::variants_search))
        .route(
            "/catalog/products/bulk-update/",
            post(catalog::products_bulk_update),
        )
        .route(
            "/catalog/products/{id}/",
            get(catalog::products_get)
                .patch(catalog::products_patch)
                .delete(catalog::products_delete),
        )
        .route(
            "/catalog/products/{product_id}/variants/",
            get(catalog::variants_list).post(catalog::variants_create),
        )
        .route(
            "/catalog/products/{product_id}/barcodes/",
            post(catalog::barcodes_create),
        )
        .route(
            "/catalog/products/{product_id}/images/",
            post(catalog::images_create),
        )
        .route(
            "/catalog/products/{product_id}/attributes/",
            post(catalog::attribute_values_upsert),
        )
        // Inventory
        .route("/inventory/locations/", get(inventory::locations_list))
        .route("/inventory/balances/", get(inventory::balances_list))
        .route("/inventory/batches/", get(inventory::batches_list))
        .route("/inventory/movements/", get(inventory::movements_list))
        .route(
            "/inventory/movements/{id}/",
            get(inventory::movement_get)
                .patch(inventory::movement_immutable_reject)
                .delete(inventory::movement_immutable_reject),
        )
        .route("/inventory/receive/", post(inventory::direct_receive))
        .route("/inventory/issue/", post(inventory::direct_issue))
        .route(
            "/inventory/reservations/",
            get(inventory::reservations_list).post(inventory::reservations_create),
        )
        .route(
            "/inventory/reservations/{id}/release/",
            post(inventory::reservation_release),
        )
        .route(
            "/inventory/transfers/",
            get(inventory::transfers_list).post(inventory::transfers_create),
        )
        .route(
            "/inventory/transfers/{id}/post/",
            post(inventory::transfer_post),
        )
        .route(
            "/inventory/transfers/{id}/receive/",
            post(inventory::transfer_receive),
        )
        .route(
            "/inventory/adjustments/",
            get(inventory::adjustments_list).post(inventory::adjustments_create),
        )
        .route(
            "/inventory/adjustments/{id}/post/",
            post(inventory::adjustment_post),
        )
        .route(
            "/inventory/counts/snapshot/",
            post(inventory::counts_snapshot_create),
        )
        .route(
            "/inventory/counts/snapshots/",
            get(inventory::counts_snapshot_list),
        )
        .route(
            "/inventory/counts/snapshots/{id}/",
            get(inventory::counts_snapshot_detail),
        )
        .route(
            "/inventory/counts/",
            get(inventory::counts_list).post(inventory::counts_create),
        )
        .route("/inventory/counts/{id}/post/", post(inventory::count_post))
        .route(
            "/inventory/rebuild-balances/",
            post(inventory::rebuild_balances),
        )
        // Purchasing
        .route(
            "/purchasing/suppliers/",
            get(purchasing::suppliers_list).post(purchasing::suppliers_create),
        )
        .route(
            "/purchasing/suppliers/{id}/",
            get(purchasing::suppliers_get).patch(purchasing::suppliers_patch),
        )
        .route(
            "/purchasing/suppliers/{supplier_id}/contacts/",
            post(purchasing::supplier_contacts_create),
        )
        .route(
            "/purchasing/purchase-orders/",
            get(purchasing::po_list).post(purchasing::po_create),
        )
        .route("/purchasing/purchase-orders/{id}/", get(purchasing::po_get))
        .route(
            "/purchasing/goods-receipts/",
            get(purchasing::grn_list).post(purchasing::grn_create),
        )
        .route(
            "/purchasing/goods-receipts/{id}/post/",
            post(purchasing::grn_post),
        )
        .route(
            "/purchasing/price-history/",
            get(purchasing::price_history_list),
        )
        // POS (Retail / Services / Hybrid — Sprint 04)
        .route(
            "/pos/registers/",
            get(pos::registers_list).post(pos::registers_create),
        )
        .route("/pos/catalog/", get(pos::pos_catalog))
        .route("/pos/shifts/", get(pos::shifts_list))
        .route("/pos/shifts/active/", get(pos::shifts_active))
        .route("/pos/shifts/open/", post(pos::shifts_open))
        .route("/pos/shifts/{id}/", get(pos::shifts_get))
        .route("/pos/shifts/{id}/close/", post(pos::shifts_close))
        .route("/pos/sales/", get(pos::sales_list).post(pos::sales_create))
        .route("/pos/sales/by-key/{key}/", get(pos::sales_by_key))
        .route("/pos/sales/{id}/", get(pos::sales_get))
        .route("/pos/sales/{id}/lines/", patch(pos::sales_lines_patch))
        .route("/pos/sales/{id}/payments/", post(pos::sales_add_payment))
        .route("/pos/sales/{id}/complete/", post(pos::sales_complete))
        .route("/pos/sales/{id}/cancel/", post(pos::sales_cancel))
        .route("/pos/sales/{id}/refund/", post(pos::sales_refund_create))
        .route("/pos/refunds/", get(pos::refunds_list))
        .route("/pos/refunds/{id}/", get(pos::refunds_get))
        .route("/pos/refunds/{id}/approve/", post(pos::refunds_approve))
        .route("/pos/refunds/{id}/reject/", post(pos::refunds_reject))
        .route("/pos/analytics/", get(pos::analytics))
        // Terminal Auth, PIN Switching & Live SSE (Sprint 05)
        .route("/terminal/devices/", get(terminal_auth::devices_list))
        .route("/terminal/devices/pair/", post(terminal_auth::devices_pair))
        .route(
            "/terminal/devices/{id}/",
            axum::routing::delete(terminal_auth::devices_delete),
        )
        .route("/terminal/staff-pin/", post(terminal_auth::staff_pin_set))
        .route("/terminal/pin-switch/", post(terminal_auth::pin_switch))
        .route(
            "/terminal/manager-override/",
            post(terminal_auth::manager_override),
        )
        .route(
            "/terminal/events/ticket/",
            post(terminal_auth::events_ticket),
        )
        .route("/terminal/events/", get(terminal_auth::events_stream))
        // Restaurant, Modifiers, Recipes, Skewer Yield & KDS (Sprint 05)
        .route(
            "/restaurant/tables/",
            get(restaurant::tables_list).post(restaurant::tables_create),
        )
        .route("/restaurant/zones/", post(restaurant::zones_create))
        .route(
            "/restaurant/modifier-groups/",
            get(restaurant::modifier_groups_list),
        )
        .route(
            "/restaurant/recipes/",
            get(restaurant::recipes_list).post(restaurant::recipes_create),
        )
        .route("/restaurant/skewers/", get(restaurant::skewers_list))
        .route(
            "/restaurant/skewers/candidates/",
            get(restaurant::skewer_candidates),
        )
        .route("/restaurant/skewers/mount/", post(restaurant::skewer_mount))
        .route(
            "/restaurant/skewers/{id}/close/",
            post(restaurant::skewer_close),
        )
        .route(
            "/restaurant/orders/",
            get(restaurant::orders_list).post(restaurant::orders_create),
        )
        .route("/restaurant/orders/{id}/", get(restaurant::orders_get))
        .route(
            "/restaurant/orders/{id}/lines/",
            post(restaurant::orders_add_lines),
        )
        .route(
            "/restaurant/orders/{id}/send-to-kitchen/",
            post(restaurant::orders_send_to_kitchen),
        )
        .route(
            "/restaurant/orders/{id}/lines/{line_id}/void/",
            post(restaurant::orders_void_line),
        )
        .route(
            "/restaurant/orders/{id}/checkout/",
            post(restaurant::orders_checkout),
        )
        .route("/kds/tickets/", get(restaurant::kds_tickets))
        .route(
            "/kds/lines/{line_id}/status/",
            post(restaurant::kds_line_status),
        )
        // Tier-1 Local Intelligence (Sprint 05)
        .route("/terminal/upsell/", get(intelligence::upsell))
        .route("/intelligence/alerts/", get(intelligence::alerts))
        .route("/intelligence/menu-matrix/", get(intelligence::menu_matrix))
        .route(
            "/intelligence/procurement-forecast/",
            get(intelligence::procurement_forecast),
        )
        // Tier-2 AI Plug-in Stub Gateway (Sprint 05)
        .route("/ai/status/", get(ai_gateway::status))
        .route("/ai/voice-order/", post(ai_gateway::voice_order))
        .route("/ai/scan-invoice/", post(ai_gateway::scan_invoice))
        .route("/ai/owner-copilot/", post(ai_gateway::owner_copilot));

    Router::new()
        .nest("/api/v1", api)
        .route("/api/schema/", get(schema_json))
        .route("/api/docs/", get(docs_html))
        .with_state(state)
        .layer(middleware::from_fn(ensure_trailing_slash))
        .layer(RequestBodyLimitLayer::new(10 * 1024 * 1024))
        .layer(TraceLayer::new_for_http())
        .layer(cors)
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        let mut sig = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("install SIGTERM handler");
        sig.recv().await;
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    tracing::info!("shutdown signal received, draining connections");
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .json()
        .init();

    let config = AppConfig::from_env()?;
    let pool = create_pool(&config.database_url, config.max_db_connections).await?;
    let bind_addr = format!("{}:{}", config.host, config.port);
    let listener = tokio::net::TcpListener::bind(&bind_addr).await?;
    tracing::info!(addr = %bind_addr, odoo_dependency = false, "mise-server listening");

    let state = AppState::new(pool, config);
    axum::serve(listener, build_router(state))
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}
