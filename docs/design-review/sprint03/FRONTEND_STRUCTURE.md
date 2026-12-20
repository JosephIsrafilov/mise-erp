# Frontend Structure (`frontend/`)

**Framework:** Angular `22.3.x` (standalone components, zoneless change detection, signals)  
**Language:** TypeScript `~6.0.0`  
**Build Tool:** `@angular/build` / `@angular/cli` (inside `node:24-alpine` in Docker)  
**Serving:** `nginx:1.27-alpine` with SPA fallback and `/api/` reverse proxy to `mise-backend:8000`  
**i18n:** `@ngx-translate/core 18.2.0` + `@ngx-translate/http-loader 18.2.0` (`useHttpBackend: true`)  
**Icons:** `@lucide/angular 1.94.0`

## Directory Tree

```text
frontend/
├── public/i18n/
│   ├── az.json                 # Azerbaijani translations
│   ├── en.json                 # English translations
│   └── ru.json                 # Russian translations (default demo UI)
└── src/
    ├── index.html              # Font imports + document title
    ├── main.ts                 # Standalone bootstrapApplication
    ├── styles.scss             # Global tokens, reset, cards, buttons, badges, .erp-* primitives
    └── app/
        ├── app.component.ts    # Root router outlet
        ├── app.config.ts       # Zoneless, HttpClient + interceptor, TranslateHttpLoader
        ├── app.routes.ts       # All application routes (auth-guarded shell)
        ├── core/
        │   ├── api.service.ts          # Sprint 02 endpoints (dashboard, profiles, audit)
        │   ├── auth.guard.ts           # Route guard redirecting unauthenticated users
        │   ├── auth.interceptor.ts     # Bearer JWT attachment & 401 refresh flow
        │   ├── auth.service.ts         # Login/logout/me/password + TenantService.reset()
        │   ├── erp-api.service.ts      # Sprint 03 endpoints (catalog, inventory, purchasing)
        │   ├── erp.models.ts           # TypeScript interfaces for ERP modules
        │   ├── i18n.service.ts         # AZ/RU/EN switcher + LocalizedText picker
        │   ├── models.ts               # Core tenancy/auth/profile/dashboard models
        │   └── tenant.service.ts       # Signals for active org/company/branch/permissions
        ├── layout/
        │   └── app-shell.component.ts  # Dark left rail, sticky topbar, scope/lang selectors
        └── features/
            ├── login/login.component.ts
            ├── dashboard/dashboard.component.ts
            ├── business-profile/business-profile.component.ts
            ├── organization/organization.component.ts
            ├── user-settings/user-settings.component.ts
            ├── catalog/
            │   ├── catalog-products.component.ts  # Products list, filters, bulk bar, drawer
            │   └── catalog-refs.component.ts      # Categories, attributes, brands, UoMs, price lists
            ├── inventory/
            │   ├── inventory-balances.component.ts # Balances, FIFO batches, reservations, quick ops
            │   └── inventory-ops.component.ts      # Movements, receipts, transfers, adjustments, counts
            └── purchasing/
                └── purchasing.component.ts         # Suppliers, POs, partial receiving, price history
```

## Routing Map

| Route | Component | Permission Visibility |
| --- | --- | --- |
| `/login` | `LoginComponent` | Public |
| `/dashboard` | `DashboardComponent` | Authenticated (finance/receipts/audit gated by perms) |
| `/catalog/products` | `CatalogProductsComponent` | `catalog.view` (`catalog.manage` for edits) |
| `/catalog/categories` | `CatalogRefsComponent` (`tab=categories`) | `catalog.view` |
| `/catalog/attributes` | `CatalogRefsComponent` (`tab=attributes`) | `catalog.view` |
| `/catalog/brands` | `CatalogRefsComponent` (`tab=brands`) | `catalog.view` |
| `/catalog/uoms` | `CatalogRefsComponent` (`tab=uoms`) | `catalog.view` |
| `/catalog/price-lists` | `CatalogRefsComponent` (`tab=price-lists`) | `catalog.view` |
| `/inventory/balances` | `InventoryBalancesComponent` | `inventory.view` |
| `/inventory/movements` | `InventoryOpsComponent` (`tab=movements`) | `inventory.view` |
| `/inventory/receipts` | `InventoryOpsComponent` (`tab=receipts`) | `purchasing.view` |
| `/inventory/transfers` | `InventoryOpsComponent` (`tab=transfers`) | `inventory.view` |
| `/inventory/adjustments` | `InventoryOpsComponent` (`tab=adjustments`) | `inventory.view` |
| `/inventory/counts` | `InventoryOpsComponent` (`tab=counts`) | `inventory.view` |
| `/purchasing/suppliers` | `PurchasingComponent` (`tab=suppliers`) | `purchasing.view` |
| `/purchasing/orders` | `PurchasingComponent` (`tab=orders`) | `purchasing.view` |
| `/purchasing/history` | `PurchasingComponent` (`tab=history`) | `purchasing.view` + `finance.view_cost` |
| `/profile` | `BusinessProfileComponent` | Authenticated (`profile.manage` for edits) |
| `/organization` | `OrganizationComponent` | Authenticated |
| `/settings` | `UserSettingsComponent` | Authenticated |

## SCSS/CSS Architecture Note
All global design tokens and shared `.mise-*` / `.erp-*` classes live in a single stylesheet: `frontend/src/styles.scss` (no Tailwind, no CSS-in-JS, no Angular Material/Bootstrap). Component-specific layout rules are inline in each standalone component's `styles` block.
