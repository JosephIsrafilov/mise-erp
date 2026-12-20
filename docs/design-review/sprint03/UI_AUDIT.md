# UI/UX Audit — Mise Sprint 03 (Independent Design Review Input)

**Date:** `2026-12-21`  
**Branch / Build:** `feat/mise-catalog-inventory` (`Angular 22.3`, `styles.scss` v0.3.0)  
**Design System Name:** *Mise Caspian Ledger Modern*  
**Purpose:** Factual inventory of the current UI tokens, components, layout dimensions, libraries, and honestly observed visual/UX issues. **No redesign was performed in Sprint 03.1.**

## 1. Color Palette (HEX / RGBA)

| Group | Token / Usage | Value |
| --- | --- | --- |
| Canvas | `--bg-canvas` (warm paper neutral) | `#F7F5F0` |
| Surface | `--bg-surface` (cards, drawers, tables) | `#FFFFFF` |
| Surface Muted | `--bg-surface-muted` (language toggle track, neutral badges) | `#F0ECE3` |
| Toolbar | `.erp-toolbar` / `.panel-head` | `#FCFBF8` |
| Table Header | `.erp-table th` | `#FAF8F4` |
| Table Row Hover | `.erp-table tbody tr:hover` | `#FAF9F5` |
| Live Metric Cell | `.fin-live` | `#F6FBF9` |
| Dark Rail | `--bg-rail` | `#121923` |
| Rail Elevated | `--bg-rail-elevated` (hover, user card) | `#1B2533` |
| Rail Text | `--text-on-rail` / `--text-on-rail-muted` / nav item / group label | `#E7ECF2` / `#8C9AAB` / `#B4BFCD` / `#6B7A8C` |
| Active Nav | background / inset indicator bar | `rgba(14, 124, 102, 0.22)` / `#26B496` |
| Borders | `--border-subtle` / `--border-strong` / row divider | `#E4DFD5` / `#CFC7B8` / `#EFEBE3` |
| Text | `--text-primary` / `--text-secondary` / `--text-muted` | `#141C24` / `#515D6B` / `#768290` |
| Primary Accent | `--accent-primary` / hover / soft bg | `#0E7C66` / `#0A6351` / `#E6F4F0` |
| Warm Accent | `--accent-warm` / soft bg / border | `#C86428` / `#FBF0E8` / `#F2CFB7` |
| Danger Accent | `--accent-danger` / soft bg / border | `#B42318` / `#FEF3F2` / `#F5C2BE` |
| Info Accent | `--accent-info` / soft bg / border | `#1D4E89` / `#E9F1FA` / `#C5DBF2` |
| Hybrid Chip | text / bg / border | `#2F5D3A` / `#EEF2EC` / `#CBDAC5` |

See machine-readable copy: [DESIGN_TOKENS.json](DESIGN_TOKENS.json).

## 2. Typography & Fonts

Loaded via Google Fonts in `frontend/src/index.html`:
- **Display / Headings:** `'Space Grotesk', system-ui, -apple-system, sans-serif` (weights 500, 600, 700)
- **Body / UI:** `'IBM Plex Sans', system-ui, -apple-system, sans-serif` (weights 400, 500, 600, 700)
- **Numeric / SKU / Monospace:** `'IBM Plex Mono', ui-monospace, SFMono-Regular, monospace` (`font-variant-numeric: tabular-nums`)

Sizes:
- Base body: `14px`, line-height `1.5`
- Page H1 (`.erp-header h1`): `22px`, weight `600`, letter-spacing `-0.025em`
- KPI numeric value (`.kpi-val`): `24px`, weight `600`
- Dashboard live valuation (`.fin-val.accent`): `20px`, weight `600`
- Drawer title (`.erp-drawer-head h2`): `16.5px`, weight `600`
- Panel heading (`.panel-head h2`): `13.5px`, weight `600`
- Table body (`.erp-table td`): `12.75px`
- Table header (`.erp-table th`): `11px` uppercase, weight `600`, tracking `0.05em`
- Badges (`.mise-badge`): `12px`, weight `600`, pill radius, `white-space: nowrap`
- Sidebar nav item: `12.75px`, weight `500`
- Sidebar group label: `10px` uppercase, weight `700`, tracking `0.08em`

## 3. Spacing, Radii, Shadows & Transitions

- **Content spacing:** `20px 24px 36px`, max-width `1400px`, section gap `16px`
- **Card padding:** `.mise-card` `20px 22px`; `.kpi-box` `14px 16px`; `.erp-toolbar` `12px 14px`; `.erp-table td/th` `9px 12px`
- **Border radius:** `--radius-sm: 6px`, `--radius-md: 10px`, `--radius-lg: 14px`, pill `999px`
- **Shadows:**
  - Card: `0 1px 2px rgba(18, 25, 35, 0.04), 0 4px 16px rgba(18, 25, 35, 0.03)`
  - Focus ring: `0 0 0 3px rgba(14, 124, 102, 0.18)`
  - Slide-over drawer: `-8px 0 32px rgba(18, 25, 35, 0.14)`
- **Transitions:** `150ms cubic-bezier(0.2, 0.8, 0.2, 1)` (hover/focus), `220ms` `fadeIn` under `prefers-reduced-motion: no-preference`.

## 4. Shell Dimensions & Breakpoints

- **Sidebar (`.rail`):** `238px` fixed column, `position: sticky; top: 0; height: 100vh; overflow-y: auto; padding: 16px 12px`.
- **Topbar (`.topbar`):** `position: sticky; top: 0; z-index: 20; padding: 10px 24px; backdrop-filter: blur(8px); background: rgba(255,255,255,0.94)`.
- **Slide-over Drawer (`.erp-drawer`):** `width: min(520px, 96vw); height: 100vh`.
- **Breakpoints:**
  - `max-width: 1024px`: `.kpi-strip` 4→2 cols, `.fin-strip` 5→2 cols, `.two-col` → 1 col
  - `max-width: 900px`: `.shell` sidebar+workspace → single stacked column (`.rail` becomes `position: static; height: auto`)
  - `max-width: 720px`: `.erp-form-grid` 2 cols → 1 col

## 5. Components, Forms, Buttons & Icons

- **Tables:** `.erp-table` inside `.mise-table-wrap` (`overflow-x: auto`); right-aligned numeric columns (`.num`) with `IBM Plex Mono`, `tabular-nums`, `white-space: nowrap`; clickable rows with subtle `#FAF9F5` hover; sortable headers (`name`, `retail_price`, `stock_on_hand`).
- **Buttons:** `.mise-btn` with variants `-primary` (`#0E7C66`), `-secondary` (white + `#CFC7B8` border), `-ghost`, plus compact `.erp-btn-sm` (`6px 11px`, `12.5px`).
- **Forms:** `.mise-input`, `.mise-select`, `.erp-input-sm` / `.erp-select-sm` (`34px` height), native `<select>` dropdowns for company/branch/filters, `.mise-label` (`12px`, `600`).
- **Alerts:** `.mise-alert` variants `-success`, `-danger`, `-warm`.
- **Icons:** `@lucide/angular 1.94.0` (`14–18px` inline SVG strokes). No external UI framework (zero Bootstrap, Tailwind, or Angular Material).

## 6. UI Libraries & SCSS Structure

- `@angular/core`, `@angular/common`, `@angular/forms`, `@angular/router` (`22.3.x`) — MIT
- `@ngx-translate/core` + `@ngx-translate/http-loader` (`18.2.0`) — MIT
- `@lucide/angular` (`1.94.0`) — ISC
- Single global stylesheet: `frontend/src/styles.scss` (~595 lines) + component-scoped inline `styles`.

## 7. Honestly Observed Visual & UX Issues (for Design Review — NOT fixed here)

1. **Mobile sidebar occupies ~full initial screen (`390x844`):** At `<=900px`, the entire vertical navigation rail stacks above the topbar and KPIs (~680px tall). Needs a collapsible mobile drawer / hamburger menu.
2. **Mobile table horizontal clipping:** Wide tables (`Recent Receipts`, `Recent Movements`, `Audit Log`, `Catalog`, `Balances`) rely on horizontal scroll inside `.mise-table-wrap`, cutting off rightmost columns (`СУММА`, `СТОИМОСТЬ`, `ВРЕМЯ`) at `390px`.
3. **Orphan 5th metric cell in `.fin-strip`:** At `1024px` and `390px`, 5 financial metrics in a 2-column grid leave `Валовая маржа` alone on row 3.
4. **Topbar `.scope-divider` on mobile:** The `1px x 28px` vertical divider remains visible between wrapped/stacked scope selectors on narrow screens.
5. **Mobile drawer backdrop sliver (`390px`):** `.erp-drawer` uses `min(520px, 96vw)`, leaving only `~15px` of backdrop to tap outside (users must tap `×` or `Cancel`).
6. **Dashboard KPI formatting inconsistency:** `dash-inventory-value` renders `11995.84 ₼` without thousands separator, while table rows below use `DecimalPipe` (`1,200.00 ₼`).
7. **Raw UUID inputs in inventory doc creation:** Transfer, Adjustment, and Inventory Count drawers require pasting a `Variant UUID` instead of using a searchable SKU selector (unlike Purchase Order creation).
8. **Missing UI screens/states:**
   - No supplier detail/contacts edit drawer (`38`).
   - No modal confirmation dialogs (`47`).
   - No desktop sidebar collapse toggle (`49`).
   - No custom styled dropdown menus (`46` uses native OS `<select>`).
   - No product image upload/preview gallery inside the product drawer yet (only API model support).
   - No client-side inline validation messages per field (relies on server error alert banner).
9. **Login pitch copy mismatch:** Headline reads *"для трёх режимов работы"* while displaying 4 mode pills (`Розница`, `Общепит`, `Услуги`, `Гибрид`).
10. **Remaining short inline Russian strings:** A few toast/error fallbacks in `catalog-products`, `catalog-refs`, `inventory-balances`, `inventory-ops`, and `purchasing` components should be moved into `public/i18n/{az,ru,en}.json`.
11. **Skeleton loading capture note:** `44_loading_state_skeleton.png` reflects live fast localhost behavior; check `SCREENSHOT_INDEX.md` for actual captured state.
12. **Zero frontend unit tests yet:** No Karma/Vitest/Jest script exists in `frontend/package.json` (currently verified via `tsc --noEmit`, `ng build`, and Playwright E2E).
