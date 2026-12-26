import { Component, DestroyRef, effect, inject, signal } from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { RouterLink } from '@angular/router';
import {
  LucideArrowLeftRight,
  LucideClock,
  LucideHistory,
  LucidePackage,
  LucidePackageCheck,
  LucideShoppingBag,
  LucideSlidersHorizontal,
  LucideTriangleAlert,
  LucideWarehouse,
} from '@lucide/angular';
import { TranslatePipe } from '@ngx-translate/core';
import { Subject, catchError, interval, of, switchMap } from 'rxjs';

import { ApiService } from '../../core/api.service';
import { AuthService } from '../../core/auth.service';
import {
  computeShortageRaw,
  formatDateTime,
  formatMoney,
  formatQty,
  formatShortDate,
  formatTime,
} from '../../core/format';
import { I18nService } from '../../core/i18n.service';
import { AuditLogItem, DashboardSummary } from '../../core/models';
import { TenantService } from '../../core/tenant.service';

@Component({
  selector: 'mise-dashboard',
  standalone: true,
  imports: [
    RouterLink,
    TranslatePipe,
    LucidePackage,
    LucideTriangleAlert,
    LucidePackageCheck,
    LucideHistory,
    LucideClock,
    LucideSlidersHorizontal,
    LucideArrowLeftRight,
    LucideShoppingBag,
    LucideWarehouse,
  ],
  template: `
    <div class="erp-page fade-in">
      <div class="erp-header">
        <div>
          <h1 data-testid="dashboard-title">{{ 'DASHBOARD.TITLE' | translate }}</h1>
          <p class="dash-meta">
            <span>{{ tenant.activeBranch()?.name || '' }}</span>
            @if (summary()?.pos_summary?.timezone; as tz) {
              <span class="meta-dot">·</span>
              <span>{{ 'DASHBOARD.TZ_LABEL' | translate: { tz } }}</span>
            }
            @if (updatedAt(); as ts) {
              <span class="meta-dot">·</span>
              <span class="tabular" data-testid="dash-updated-at">{{ 'DASHBOARD.UPDATED_AT' | translate: { time: timeLabel(ts) } }}</span>
            }
            <span class="live-chip" [class.stale]="isStale()" data-testid="dash-live-badge">
              {{ (isStale() ? 'DASHBOARD.STALE_BADGE' : 'DASHBOARD.LIVE_BADGE') | translate }}
            </span>
          </p>
        </div>

        <div class="erp-actions">
          @if (tenant.hasPermission('finance.view_reports')) {
            <select
              class="erp-select-sm"
              [value]="period()"
              (change)="onPeriodChange($event)"
              data-testid="dash-period-select"
            >
              <option value="today">{{ 'DASHBOARD.PERIOD_TODAY' | translate }}</option>
              <option value="week">{{ 'DASHBOARD.PERIOD_WEEK' | translate }}</option>
              <option value="month">{{ 'DASHBOARD.PERIOD_MONTH' | translate }}</option>
              <option value="all">{{ 'DASHBOARD.PERIOD_ALL' | translate }}</option>
            </select>
          }
          @if (tenant.hasPermission('pos.sell')) {
            <a routerLink="/terminal" class="mise-btn mise-btn-primary erp-btn-sm" data-testid="dash-open-terminal-btn">
              {{ 'NAV.TERMINAL' | translate }}
            </a>
            <a routerLink="/pos" class="mise-btn mise-btn-secondary erp-btn-sm" data-testid="dash-open-pos-btn">
              <svg lucideShoppingBag [size]="15"></svg>
              {{ 'DASHBOARD.OPEN_POS_BTN' | translate }}
            </a>
          }
          @if (tenant.hasPermission('kitchen.view') || tenant.hasPermission('kitchen.manage')) {
            <a routerLink="/kds" class="mise-btn mise-btn-secondary erp-btn-sm" data-testid="dash-open-kds-btn">
              {{ 'NAV.KDS' | translate }}
            </a>
          }
          @if (tenant.hasPermission('intelligence.view') || tenant.hasPermission('finance.view_reports')) {
            <a routerLink="/intelligence" class="mise-btn mise-btn-secondary erp-btn-sm" data-testid="dash-open-intel-btn">
              {{ 'NAV.INTELLIGENCE' | translate }}
            </a>
          }
          @if (tenant.hasPermission('inventory.manage')) {
            <a routerLink="/inventory/transfers" class="mise-btn mise-btn-secondary erp-btn-sm">
              <svg lucideArrowLeftRight [size]="15"></svg>
              {{ 'DASHBOARD.NEW_TRANSFER' | translate }}
            </a>
          }
          @if (tenant.hasPermission('catalog.view')) {
            <a routerLink="/catalog/products" class="mise-btn mise-btn-secondary erp-btn-sm">
              <svg lucidePackage [size]="15"></svg>
              {{ 'NAV.CATALOG_PRODUCTS' | translate }}
            </a>
          }
          @if (tenant.hasPermission('profile.manage')) {
            <a routerLink="/profile" class="mise-btn mise-btn-secondary erp-btn-sm">
              <svg lucideSlidersHorizontal [size]="15"></svg>
              {{ 'DASHBOARD.CONFIGURE_PROFILE' | translate }}
            </a>
          }
        </div>
      </div>

      @if (errorMsg()) {
        <div class="mise-alert mise-alert-danger" role="alert">
          <div class="mise-alert-body">
            <svg lucideTriangleAlert [size]="16" style="flex-shrink:0;margin-top:1px"></svg>
            <span>{{ errorMsg() }}</span>
          </div>
          <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="reload()">
            {{ 'COMMON.RETRY' | translate }}
          </button>
        </div>
      }

      @if (loading()) {
        <section class="kpi-strip">
          @for (i of [1,2,3,4]; track i) {
            <div class="kpi-box">
              <div class="erp-skeleton-row" style="width: 55%"></div>
              <div class="erp-skeleton-row" style="width: 75%; height: 28px; margin-top: 6px;"></div>
            </div>
          }
        </section>
        <section class="erp-panel" style="padding: 16px; display: flex; flex-direction: column; gap: 10px;">
          <div class="erp-skeleton-row" style="width: 35%"></div>
          <div class="erp-skeleton-row" style="width: 100%"></div>
          <div class="erp-skeleton-row" style="width: 90%"></div>
        </section>
      } @else if (summary(); as s) {
        <!-- Primary KPI row (tablet 2x2; mobile orders shortage + stock value first) -->
        <section class="kpi-strip" [class.kpi-three]="!(s.financial_access_granted && s.financial_metrics)">
          @if (s.financial_access_granted && s.financial_metrics; as fm) {
            <div class="kpi-box kpi-value-card" data-testid="finance-metrics-panel">
              <span class="kpi-label">{{ 'DASHBOARD.KPI_INVENTORY_VALUE' | translate }}</span>
              <span class="kpi-val tabular accent" data-testid="dash-inventory-value">{{ money(fm.inventory_value) }}</span>
              <span class="kpi-sub">{{ 'DASHBOARD.KPI_INVENTORY_VALUE_SUB' | translate }}</span>
            </div>
          }

          <a
            routerLink="/inventory/balances"
            [queryParams]="{ low_stock: 'true' }"
            class="kpi-box kpi-low-card kpi-link"
          >
            <span class="kpi-label">{{ 'DASHBOARD.KPI_LOW_STOCK' | translate }}</span>
            <span class="kpi-val tabular" [class.warn]="s.low_stock_count > 0" data-testid="dash-low-stock-count">{{ s.low_stock_count }}</span>
            <span class="kpi-sub">
              {{ (s.low_stock_count > 0 ? 'DASHBOARD.KPI_LOW_STOCK_WARN' : 'DASHBOARD.KPI_LOW_STOCK_OK') | translate }}
            </span>
          </a>

          <div class="kpi-box kpi-products-card">
            <span class="kpi-label">{{ 'DASHBOARD.KPI_PRODUCTS' | translate }}</span>
            <span class="kpi-val tabular" data-testid="dash-products-count">{{ s.catalog_products_count }}</span>
            <span class="kpi-sub">
              {{ 'DASHBOARD.KPI_PRODUCTS_SUB' | translate: { count: s.categories_count } }}
            </span>
          </div>

          <div class="kpi-box kpi-wh-card">
            <span class="kpi-label">{{ 'DASHBOARD.KPI_WAREHOUSES' | translate }}</span>
            <span class="kpi-val tabular">{{ s.warehouses_count }}</span>
            <span class="kpi-sub">{{ 'DASHBOARD.KPI_WAREHOUSES_SUB' | translate }}</span>
          </div>
        </section>

        <!-- Real POS sales metrics shown for Owner/Manager/Accountant (no fake figures, profit != net profit) -->
        @if (s.financial_access_granted && s.financial_metrics?.sales_data_available && s.financial_metrics; as fm) {
          @if (needsManagerAttention(fm)) {
            <div class="mise-alert mise-alert-warning" data-testid="dash-discrepancy-alert">
              <svg lucideTriangleAlert [size]="16"></svg>
              <span>{{ 'DASHBOARD.DISCREPANCY_ALERT' | translate: { pending: fm.pending_refunds_count ?? 0, diff: money(fm.cash_discrepancies_total) } }}</span>
              <a routerLink="/pos/shifts" class="panel-link">{{ 'POS.SHIFTS_TITLE' | translate }} →</a>
            </div>
          }
          <section class="erp-panel" data-testid="sales-metrics-panel">
            <div class="panel-head">
              <h2>{{ 'DASHBOARD.SALES_TITLE' | translate }}</h2>
              <a routerLink="/pos/receipts" class="panel-link" data-testid="dash-sales-drilldown">{{ 'NAV.POS_RECEIPTS' | translate }} →</a>
            </div>
            <div class="sales-strip">
              <a routerLink="/pos/receipts" class="sales-cell sales-link">
                <span class="kpi-label">{{ 'DASHBOARD.SALES_NET' | translate }}</span>
                <span class="kpi-val tabular" data-testid="dash-net-sales">{{ money(fm.net_sales) }}</span>
              </a>
              <a routerLink="/pos/receipts" class="sales-cell sales-link">
                <span class="kpi-label">{{ 'DASHBOARD.SALES_COUNT' | translate }}</span>
                <span class="kpi-val tabular" data-testid="dash-sales-count">{{ fm.sales_count ?? 0 }}</span>
              </a>
              <a routerLink="/pos/receipts" class="sales-cell sales-link">
                <span class="kpi-label">{{ 'DASHBOARD.SALES_REFUNDS' | translate }}</span>
                <span class="kpi-val tabular" data-testid="dash-refunds-total">{{ money(fm.refunds_total) }}</span>
              </a>
              <div class="sales-cell">
                <span class="kpi-label">{{ 'DASHBOARD.SALES_PROFIT' | translate }}</span>
                <span class="kpi-val tabular accent" data-testid="dash-gross-profit">{{ money(fm.gross_profit) }}</span>
                <span class="kpi-sub">{{ 'DASHBOARD.SALES_PROFIT_NOTE' | translate }}</span>
              </div>
              <a routerLink="/pos/shifts" class="sales-cell sales-link">
                <span class="kpi-label">{{ 'DASHBOARD.OPEN_SHIFTS' | translate }}</span>
                <span class="kpi-val tabular" data-testid="dash-open-shifts">{{ fm.open_shifts_count ?? 0 }}</span>
              </a>
            </div>
          </section>
        }

        <!-- Row 2: 60% Low Stock / 40% Recent Receipts (expands 100% if receipts hidden) -->
        <div class="main-split" [class.single-col]="!tenant.hasPermission('purchasing.view')">
          <section class="erp-panel">
            <div class="panel-head">
              <h2>
                <svg lucideTriangleAlert [size]="16" class="icon-warn"></svg>
                {{ 'DASHBOARD.LOW_STOCK_TITLE' | translate }}
              </h2>
              @if (tenant.hasPermission('inventory.view')) {
                <a routerLink="/inventory/balances" [queryParams]="{ low_stock: 'true' }" class="panel-link" data-testid="dash-low-stock-link">
                  {{ 'DASHBOARD.LOW_STOCK_ALL' | translate }} →
                </a>
              }
            </div>

            @if (s.low_stock_items.length) {
              <div class="desktop-only-table mise-table-wrap">
                <table class="erp-table">
                  <thead>
                    <tr>
                      <th>{{ 'CATALOG.COL_PRODUCT' | translate }}</th>
                      <th>{{ 'INV.COL_WAREHOUSE' | translate }}</th>
                      <th class="num">{{ 'INV.COL_ON_HAND' | translate }}</th>
                      <th class="num">{{ 'INV.COL_MIN' | translate }}</th>
                      <th class="num">{{ 'DASHBOARD.COL_SHORTAGE' | translate }}</th>
                    </tr>
                  </thead>
                  <tbody>
                    @for (item of s.low_stock_items.slice(0, 5); track item.row_key) {
                      <tr class="row-tall">
                        <td>
                          <strong>{{ item.product_name }}</strong>
                          <span class="sub mono">{{ item.sku }}</span>
                        </td>
                        <td>{{ item.warehouse_name }}</td>
                        <td class="num text-warn">{{ qty(item.on_hand_qty) }} {{ item.uom_symbol }}</td>
                        <td class="num text-muted">{{ qty(item.min_stock_qty) }}</td>
                        <td class="num text-warn"><strong>{{ shortage(item.on_hand_qty, item.min_stock_qty) }} {{ item.uom_symbol }}</strong></td>
                      </tr>
                    }
                  </tbody>
                </table>
              </div>

              <div class="mobile-card-list">
                @for (item of s.low_stock_items.slice(0, 5); track item.row_key) {
                  <div class="m-card">
                    <div class="m-card-top">
                      <div>
                        <div class="m-card-title">{{ item.product_name }}</div>
                        <div class="m-card-sub"><span class="mono">{{ item.sku }}</span> · {{ item.warehouse_name }}</div>
                      </div>
                      <span class="m-card-price text-warn">−{{ shortage(item.on_hand_qty, item.min_stock_qty) }} {{ item.uom_symbol }}</span>
                    </div>
                    <div class="m-card-meta">
                      <span class="tabular">{{ 'INV.COL_ON_HAND' | translate }}: {{ qty(item.on_hand_qty) }}</span>
                      <span class="tabular">{{ 'INV.COL_MIN' | translate }}: {{ qty(item.min_stock_qty) }}</span>
                    </div>
                  </div>
                }
              </div>
            } @else {
              <div class="erp-empty"><p>{{ 'DASHBOARD.LOW_STOCK_EMPTY' | translate }}</p></div>
            }
          </section>

          @if (tenant.hasPermission('purchasing.view')) {
            <section class="erp-panel">
              <div class="panel-head">
                <h2>
                  <svg lucidePackageCheck [size]="16"></svg>
                  {{ 'DASHBOARD.RECENT_RECEIPTS_TITLE' | translate }}
                </h2>
                <a routerLink="/inventory/receipts" class="panel-link">{{ 'NAV.INV_RECEIPTS' | translate }} →</a>
              </div>
              @if (s.recent_receipts.length) {
                <div class="desktop-only-table mise-table-wrap">
                  <table class="erp-table">
                    <thead>
                      <tr>
                        <th>{{ 'INV.COL_DOC' | translate }}</th>
                        <th>{{ 'PURCH.COL_SUPPLIER' | translate }}</th>
                        <th class="num">{{ 'COMMON.DATE' | translate }}</th>
                        @if (tenant.hasPermission('finance.view_cost')) {
                          <th class="num">{{ 'PURCH.COL_TOTAL' | translate }}</th>
                        }
                      </tr>
                    </thead>
                    <tbody>
                      @for (r of s.recent_receipts.slice(0, 5); track r.id) {
                        <tr>
                          <td class="mono doc-code">{{ r.number }}</td>
                          <td>{{ r.supplier_name }}</td>
                          <td class="num text-muted">{{ shortDate(r.received_at) }}</td>
                          @if (tenant.hasPermission('finance.view_cost')) {
                            <td class="num">{{ money(r.total_amount) }}</td>
                          }
                        </tr>
                      }
                    </tbody>
                  </table>
                </div>

                <div class="mobile-card-list">
                  @for (r of s.recent_receipts.slice(0, 5); track r.id) {
                    <div class="m-card">
                      <div class="m-card-top">
                        <div>
                          <div class="m-card-title">{{ r.supplier_name }}</div>
                          <div class="m-card-sub"><span class="mono">{{ r.number }}</span> · {{ shortDate(r.received_at) }}</div>
                        </div>
                        @if (tenant.hasPermission('finance.view_cost')) {
                          <span class="m-card-price">{{ money(r.total_amount) }}</span>
                        }
                      </div>
                    </div>
                  }
                </div>
              } @else {
                <div class="erp-empty"><p>{{ 'DASHBOARD.RECENT_RECEIPTS_EMPTY' | translate }}</p></div>
              }
            </section>
          }
        </div>

        <!-- Quick navigation links for roles focused on operations (e.g. Cashier) -->
        @if (!tenant.hasPermission('purchasing.view') && tenant.hasPermission('inventory.view')) {
          <section class="erp-panel quick-bar">
            <h2>{{ 'DASHBOARD.QUICK_ACTIONS' | translate }}</h2>
            <div class="erp-actions">
              <a routerLink="/catalog/products" class="mise-btn mise-btn-secondary erp-btn-sm">
                <svg lucidePackage [size]="15"></svg>
                {{ 'NAV.CATALOG_PRODUCTS' | translate }}
              </a>
              <a routerLink="/inventory/balances" class="mise-btn mise-btn-secondary erp-btn-sm">
                <svg lucideWarehouse [size]="15"></svg>
                {{ 'DASHBOARD.VIEW_BALANCES' | translate }}
              </a>
            </div>
          </section>
        }

        <!-- Row 3: Movements (and audit strictly for audit.view) -->
        <div class="secondary-split" [class.single-col]="!tenant.hasPermission('audit.view')">
          @if (tenant.hasPermission('inventory.view')) {
            <section class="erp-panel">
              <div class="panel-head">
                <h2>
                  <svg lucideHistory [size]="16"></svg>
                  {{ 'DASHBOARD.RECENT_MOVEMENTS_TITLE' | translate }}
                </h2>
                <a routerLink="/inventory/movements" class="panel-link">{{ 'NAV.INV_MOVEMENTS' | translate }} →</a>
              </div>
              @if (s.recent_movements.length) {
                <div class="desktop-only-table mise-table-wrap">
                  <table class="erp-table">
                    <thead>
                      <tr>
                        <th>{{ 'COMMON.DATE' | translate }}</th>
                        <th>{{ 'CATALOG.COL_PRODUCT' | translate }}</th>
                        <th>{{ 'INV.COL_DOC' | translate }}</th>
                        <th class="num">{{ 'COMMON.QTY' | translate }}</th>
                        @if (tenant.hasPermission('finance.view_cost')) {
                          <th class="num">{{ 'INV.COL_VALUE' | translate }}</th>
                        }
                      </tr>
                    </thead>
                    <tbody>
                      @for (m of s.recent_movements.slice(0, 6); track m.id) {
                        <tr class="row-tall">
                          <td class="num text-muted">{{ dateTime(m.posted_at) }}</td>
                          <td>
                            <strong>{{ m.product_name }}</strong>
                            <span class="sub mono">{{ m.sku }}</span>
                          </td>
                          <td>
                            <span class="mise-badge" [class.mise-badge-teal]="m.direction === 'in'" [class.mise-badge-warm]="m.direction === 'out'">
                              {{ 'MOV.' + m.movement_type | translate }}
                            </span>
                            @if (m.reference_code) {
                              <span class="sub mono">{{ m.reference_code }}</span>
                            }
                          </td>
                          <td class="num"><strong>{{ m.direction === 'in' ? '+' : '−' }}{{ qty(m.qty) }}</strong></td>
                          @if (tenant.hasPermission('finance.view_cost')) {
                            <td class="num">{{ money(m.total_cost) }}</td>
                          }
                        </tr>
                      }
                    </tbody>
                  </table>
                </div>

                <div class="mobile-card-list">
                  @for (m of s.recent_movements.slice(0, 6); track m.id) {
                    <div class="m-card">
                      <div class="m-card-top">
                        <div>
                          <div class="m-card-title">{{ m.product_name }}</div>
                          <div class="m-card-sub">
                            {{ 'MOV.' + m.movement_type | translate }}
                            @if (m.reference_code) { · <span class="mono">{{ m.reference_code }}</span> }
                          </div>
                        </div>
                        <span class="m-card-price">{{ m.direction === 'in' ? '+' : '−' }}{{ qty(m.qty) }}</span>
                      </div>
                      <div class="m-card-meta">
                        <span class="tabular">{{ dateTime(m.posted_at) }}</span>
                        @if (tenant.hasPermission('finance.view_cost')) {
                          <span class="tabular">{{ money(m.total_cost) }}</span>
                        }
                      </div>
                    </div>
                  }
                </div>
              } @else {
                <div class="erp-empty"><p>{{ 'DASHBOARD.RECENT_MOVEMENTS_EMPTY' | translate }}</p></div>
              }
            </section>
          }

          @if (tenant.hasPermission('audit.view')) {
            <section class="erp-panel" data-testid="audit-panel">
              <div class="panel-head">
                <h2>
                  <svg lucideClock [size]="16"></svg>
                  {{ 'DASHBOARD.AUDIT_TITLE' | translate }}
                </h2>
              </div>
              @if (auditState() === 'loading') {
                <div class="erp-empty" data-testid="audit-loading"><p>{{ 'COMMON.LOADING' | translate }}</p></div>
              } @else if (auditState() === 'error') {
                <div class="erp-empty" data-testid="audit-error">
                  <p>{{ 'DASHBOARD.AUDIT_ERROR' | translate }}</p>
                  <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" data-testid="audit-retry-btn" (click)="reloadAudit()">
                    {{ 'COMMON.RETRY' | translate }}
                  </button>
                </div>
              } @else if (auditLogs().length === 0) {
                <div class="erp-empty" data-testid="audit-empty"><p>{{ 'DASHBOARD.AUDIT_EMPTY' | translate }}</p></div>
              } @else {
                <div class="desktop-only-table mise-table-wrap">
                  <table class="erp-table" data-testid="audit-table">
                    <thead>
                      <tr>
                        <th>{{ 'DASHBOARD.AUDIT_ACTION' | translate }}</th>
                        <th>{{ 'DASHBOARD.AUDIT_ACTOR' | translate }}</th>
                        <th class="num">{{ 'DASHBOARD.AUDIT_TIME' | translate }}</th>
                      </tr>
                    </thead>
                    <tbody>
                      @for (log of auditLogs(); track log.id) {
                        <tr>
                          <td class="mono">{{ log.action }}</td>
                          <td class="text-muted">{{ log.actor_email || 'system' }}</td>
                          <td class="num text-muted">{{ dateTime(log.created_at) }}</td>
                        </tr>
                      }
                    </tbody>
                  </table>
                </div>

                <div class="mobile-card-list" data-testid="audit-mobile-list">
                  @for (log of auditLogs(); track log.id) {
                    <div class="m-card">
                      <div class="m-card-top">
                        <div class="m-card-title mono">{{ log.action }}</div>
                      </div>
                      <div class="m-card-meta">
                        <span>{{ log.actor_email || 'system' }}</span>
                        <span class="tabular">{{ dateTime(log.created_at) }}</span>
                      </div>
                    </div>
                  }
                </div>
              }
            </section>
          }
        </div>
      }
    </div>
  `,
  styles: `
    .doc-code {
      white-space: nowrap;
      font-size: 12.5px;
    }

    .dash-meta {
      display: flex;
      align-items: center;
      gap: 6px;
      flex-wrap: wrap;
    }

    .meta-dot {
      color: var(--text-muted);
    }

    .live-chip {
      font-size: 11px;
      font-weight: 600;
      padding: 2px 8px;
      border-radius: 999px;
      background: var(--accent-primary-soft);
      color: #095848;
    }

    .live-chip.stale {
      background: #fef2f2;
      color: #b91c1c;
    }

    .sales-link {
      text-decoration: none;
      color: inherit;
    }

    .sales-link:hover {
      background: var(--bg-canvas);
    }

    .kpi-strip {
      display: grid;
      grid-template-columns: repeat(4, minmax(0, 1fr));
      gap: 12px;
    }

    .kpi-strip.kpi-three {
      grid-template-columns: repeat(3, minmax(0, 1fr));
    }

    .kpi-box {
      background: var(--bg-surface);
      border: 1px solid var(--border-subtle);
      border-radius: var(--radius-md);
      padding: 16px;
      display: flex;
      flex-direction: column;
      gap: 4px;
      color: inherit;
      text-decoration: none;
    }

    .kpi-link:hover {
      border-color: var(--accent-primary);
      text-decoration: none;
    }

    .kpi-label {
      font-size: 12px;
      line-height: 16px;
      font-weight: 600;
      color: var(--text-secondary);
    }

    .kpi-val {
      font-family: var(--font-body);
      font-size: 26px;
      line-height: 32px;
      font-weight: 600;
      color: var(--text-primary);
      letter-spacing: -0.02em;
      overflow-wrap: anywhere;
    }

    .kpi-val.accent {
      color: var(--accent-primary);
    }

    .kpi-val.warn {
      color: var(--accent-warm);
    }

    .kpi-sub {
      font-size: 12px;
      line-height: 16px;
      color: var(--text-secondary);
    }

    .sales-strip {
      display: grid;
      grid-template-columns: repeat(auto-fit, minmax(160px, 1fr));
    }

    .sales-cell {
      padding: 16px;
      border-right: 1px solid var(--border-subtle);
      display: flex;
      flex-direction: column;
      gap: 4px;
    }

    .sales-cell:last-child {
      border-right: none;
    }

    .panel-head {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 12px;
      padding: 12px 16px;
      border-bottom: 1px solid var(--border-subtle);
      background: var(--bg-surface-subtle);
      flex-wrap: wrap;
    }

    .panel-head h2 {
      font-size: 16px;
      line-height: 22px;
      font-weight: 600;
      display: inline-flex;
      align-items: center;
      gap: 8px;
    }

    .icon-warn {
      color: var(--accent-warm);
    }

    .panel-link {
      font-size: 13px;
      font-weight: 600;
      white-space: nowrap;
    }

    .main-split {
      display: grid;
      grid-template-columns: minmax(0, 3fr) minmax(0, 2fr);
      gap: 16px;
      align-items: start;
    }

    .secondary-split {
      display: grid;
      grid-template-columns: minmax(0, 1.35fr) minmax(0, 1fr);
      gap: 16px;
      align-items: start;
    }

    .main-split.single-col,
    .secondary-split.single-col {
      grid-template-columns: 1fr;
    }

    .quick-bar {
      padding: 16px;
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 12px;
      flex-wrap: wrap;
    }

    @media (max-width: 1279px) {
      .kpi-strip,
      .kpi-strip.kpi-three {
        grid-template-columns: repeat(2, minmax(0, 1fr));
      }

      .main-split,
      .secondary-split {
        grid-template-columns: 1fr;
      }
    }

    @media (max-width: 1023px) {
      .kpi-strip,
      .kpi-strip.kpi-three {
        grid-template-columns: repeat(2, minmax(0, 1fr));
      }
    }

    @media (max-width: 767px) {
      .kpi-strip,
      .kpi-strip.kpi-three {
        grid-template-columns: repeat(2, minmax(0, 1fr));
      }

      /* Mobile priority: shortage & inventory value first */
      .kpi-low-card { order: 1; }
      .kpi-value-card { order: 2; }
      .kpi-products-card { order: 3; }
      .kpi-wh-card { order: 4; }

      .kpi-box {
        padding: 12px;
      }

      .kpi-val {
        font-size: clamp(16px, 4.4vw, 22px);
        line-height: 24px;
      }

      .erp-header .erp-actions {
        width: 100%;
        display: grid;
        grid-template-columns: repeat(2, minmax(0, 1fr));
      }

      .erp-header .erp-actions .mise-btn-primary {
        grid-column: 1 / -1;
      }
    }
  `,
})
export class DashboardComponent {
  private readonly api = inject(ApiService);
  private readonly auth = inject(AuthService);
  private readonly destroyRef = inject(DestroyRef);
  readonly tenant = inject(TenantService);
  readonly i18n = inject(I18nService);

  readonly loading = signal(false);
  readonly errorMsg = signal('');
  readonly summary = signal<DashboardSummary | null>(null);
  readonly auditLogs = signal<AuditLogItem[]>([]);
  readonly auditState = signal<'loading' | 'ready' | 'error'>('loading');
  readonly updatedAt = signal<Date | null>(null);
  readonly period = signal<'today' | 'week' | 'month' | 'all'>('today');
  readonly isStale = signal(false);

  private readonly trigger$ = new Subject<{ branchId: string; version: number; sessionVer: number; silent: boolean; period: string }>();

  constructor() {
    this.trigger$
      .pipe(
        switchMap(({ branchId, version, sessionVer, silent, period }) =>
          this.api.getDashboardSummary(branchId, period).pipe(
            switchMap((data) => of({ __ok: true as const, data, sessionVer })),
            catchError(() => of({ __err: true as const, branchId, version, sessionVer, silent }))
          )
        ),
        takeUntilDestroyed(this.destroyRef)
      )
      .subscribe((res) => {
        if (res.sessionVer !== this.auth.sessionVersion()) return;
        const activeId = this.tenant.activeBranch()?.id;
        if ('__err' in res) {
          if (res.branchId !== activeId) return;
          if (res.silent && this.summary()) {
            this.isStale.set(true);
            return;
          }
          this.summary.set(null);
          this.errorMsg.set(this.i18n.currentLang() === 'az' ? 'Filial xülasəsi yüklənmədi.' : this.i18n.currentLang() === 'en' ? 'Could not load branch summary.' : 'Не удалось загрузить сводку филиала.');
          this.loading.set(false);
          return;
        }
        if (res.data.branch.id !== activeId) return;
        this.errorMsg.set('');
        this.isStale.set(false);
        this.summary.set(res.data);
        this.updatedAt.set(new Date());
        this.loading.set(false);
      });

    interval(5000)
      .pipe(takeUntilDestroyed(this.destroyRef))
      .subscribe(() => {
        if (!this.auth.isAuthenticated()) return;
        const branch = this.tenant.activeBranch();
        if (!branch || this.loading()) return;
        this.trigger$.next({
          branchId: branch.id,
          version: this.tenant.scopeVersion(),
          sessionVer: this.auth.sessionVersion(),
          silent: true,
          period: this.period(),
        });
      });

    effect(() => {
      const branch = this.tenant.activeBranch();
      const version = this.tenant.scopeVersion();
      const sessionVer = this.auth.sessionVersion();
      const p = this.period();
      if (!branch) {
        this.summary.set(null);
        this.auditLogs.set([]);
        this.updatedAt.set(null);
        this.loading.set(false);
        return;
      }
      // Clear stale branch data immediately before loading the newly selected branch.
      this.summary.set(null);
      this.auditLogs.set([]);
      this.updatedAt.set(null);
      this.errorMsg.set('');
      this.isStale.set(false);
      this.loading.set(true);
      this.trigger$.next({ branchId: branch.id, version, sessionVer, silent: false, period: p });

      if (this.tenant.hasPermission('audit.view')) {
        this.loadAuditForBranch(branch.id, sessionVer);
      } else {
        this.auditLogs.set([]);
        this.auditState.set('ready');
      }
    });
  }

  onPeriodChange(ev: Event): void {
    const val = (ev.target as HTMLSelectElement).value as 'today' | 'week' | 'month' | 'all';
    this.period.set(val);
  }

  needsManagerAttention(fm: { pending_refunds_count?: number; cash_discrepancies_total?: string }): boolean {
    return (fm.pending_refunds_count ?? 0) > 0 || Number(fm.cash_discrepancies_total ?? '0') !== 0;
  }

  reloadAudit(): void {
    const branch = this.tenant.activeBranch();
    if (branch && this.tenant.hasPermission('audit.view')) {
      this.loadAuditForBranch(branch.id, this.auth.sessionVersion());
    }
  }

  private loadAuditForBranch(expectedBranchId: string, expectedSessionVer: number): void {
    this.auditState.set('loading');
    this.api
      .getAuditLogs(expectedBranchId, 6)
      .pipe(takeUntilDestroyed(this.destroyRef))
      .subscribe({
        next: (logs) => {
          if (
            this.auth.sessionVersion() === expectedSessionVer &&
            this.tenant.activeBranch()?.id === expectedBranchId
          ) {
            this.auditLogs.set(logs);
            this.auditState.set('ready');
          }
        },
        error: () => {
          if (
            this.auth.sessionVersion() === expectedSessionVer &&
            this.tenant.activeBranch()?.id === expectedBranchId
          ) {
            this.auditLogs.set([]);
            this.auditState.set('error');
          }
        },
      });
  }

  reload(): void {
    const branch = this.tenant.activeBranch();
    if (!branch) return;
    this.errorMsg.set('');
    this.loading.set(true);
    this.trigger$.next({
      branchId: branch.id,
      version: this.tenant.scopeVersion(),
      sessionVer: this.auth.sessionVersion(),
      silent: false,
      period: this.period(),
    });
  }

  money(v: string | null | undefined): string {
    return formatMoney(v, this.i18n.currentLang());
  }

  qty(v: string | null | undefined): string {
    return formatQty(v, this.i18n.currentLang());
  }

  shortage(onHand: string, minQty: string): string {
    return formatQty(computeShortageRaw(onHand, minQty), this.i18n.currentLang());
  }

  shortDate(iso: string | null | undefined): string {
    return formatShortDate(iso, this.i18n.currentLang());
  }

  dateTime(iso: string | null | undefined): string {
    return formatDateTime(iso, this.i18n.currentLang());
  }

  timeLabel(d: Date): string {
    return formatTime(d, this.i18n.currentLang());
  }
}
