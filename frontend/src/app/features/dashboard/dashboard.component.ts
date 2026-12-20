import { DatePipe, DecimalPipe } from '@angular/common';
import { Component, effect, inject, signal } from '@angular/core';
import { RouterLink } from '@angular/router';
import {
  LucideClock,
  LucideHistory,
  LucideLock,
  LucidePackage,
  LucidePackageCheck,
  LucideSlidersHorizontal,
  LucideTriangleAlert,
} from '@lucide/angular';
import { TranslatePipe } from '@ngx-translate/core';

import { ApiService } from '../../core/api.service';
import { I18nService } from '../../core/i18n.service';
import { AuditLogItem, DashboardSummary } from '../../core/models';
import { TenantService } from '../../core/tenant.service';

@Component({
  selector: 'mise-dashboard',
  standalone: true,
  imports: [
    RouterLink,
    DatePipe,
    DecimalPipe,
    TranslatePipe,
    LucidePackage,
    LucideTriangleAlert,
    LucidePackageCheck,
    LucideHistory,
    LucideLock,
    LucideClock,
    LucideSlidersHorizontal,
  ],
  template: `
    <div class="erp-page fade-in">
      <div class="erp-header">
        <div>
          <h1>{{ 'DASHBOARD.TITLE' | translate }}</h1>
          <p>{{ 'DASHBOARD.SUBTITLE' | translate }}</p>
        </div>
        <div class="erp-actions">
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

      @if (loading()) {
        <section class="erp-panel" style="padding: 18px; display: flex; flex-direction: column; gap: 10px;">
          <div class="erp-skeleton-row" style="width: 45%"></div>
          <div class="erp-skeleton-row" style="width: 100%"></div>
          <div class="erp-skeleton-row" style="width: 85%"></div>
        </section>
      } @else if (summary(); as s) {
        <section class="kpi-strip">
          <div class="kpi-box">
            <span class="kpi-label">{{ 'DASHBOARD.KPI_PRODUCTS' | translate }}</span>
            <span class="kpi-val mono" data-testid="dash-products-count">{{ s.catalog_products_count }}</span>
            <span class="kpi-sub">{{ s.company.name }}</span>
          </div>
          <div class="kpi-box">
            <span class="kpi-label">{{ 'DASHBOARD.KPI_WAREHOUSES' | translate }}</span>
            <span class="kpi-val mono">{{ s.warehouses_count }}</span>
            <span class="kpi-sub">{{ s.branch.name }}</span>
          </div>
          <div class="kpi-box">
            <span class="kpi-label">{{ 'DASHBOARD.KPI_LOW_STOCK' | translate }}</span>
            <span class="kpi-val mono" [class.warn]="s.low_stock_count > 0" data-testid="dash-low-stock-count">{{ s.low_stock_count }}</span>
            <span class="kpi-sub">{{ 'DASHBOARD.KPI_CATEGORIES' | translate }}: <span class="mono" data-testid="dash-categories-count">{{ s.categories_count }}</span></span>
          </div>
          <div class="kpi-box">
            <span class="kpi-label">{{ 'DASHBOARD.KPI_MODE' | translate }}</span>
            <span class="kpi-val-sm" data-testid="dash-mode">{{ s.business_profile ? ('MODES.' + s.business_profile.mode | translate) : '—' }}</span>
            <span class="kpi-sub" data-testid="dash-template">{{ s.business_profile ? i18n.pick(s.business_profile.template_labels, s.business_profile.template_code) : '—' }}</span>
          </div>
        </section>

        @if (s.financial_access_granted && s.financial_metrics; as fm) {
          <section class="erp-panel fin-panel" data-testid="finance-metrics-panel">
            <div class="panel-head">
              <h2>{{ 'DASHBOARD.FINANCE_TITLE' | translate }}</h2>
              <span class="mise-badge mise-badge-teal">{{ 'DASHBOARD.FINANCE_REAL_BADGE' | translate }}</span>
            </div>
            <div class="fin-strip">
              <div class="fin-cell fin-live">
                <span class="fin-label">{{ 'DASHBOARD.INVENTORY_VALUE' | translate }}</span>
                <span class="fin-val mono accent" data-testid="dash-inventory-value">{{ fm.inventory_value }} ₼</span>
              </div>
              <div class="fin-cell">
                <span class="fin-label">{{ 'DASHBOARD.NET_SALES' | translate }}</span>
                <span class="fin-val muted">{{ fm.net_sales !== null ? fm.net_sales + ' ₼' : ('DASHBOARD.UNAVAILABLE_SALES' | translate) }}</span>
              </div>
              <div class="fin-cell">
                <span class="fin-label">{{ 'DASHBOARD.COST_BASIS' | translate }}</span>
                <span class="fin-val muted">{{ fm.cost_basis !== null ? fm.cost_basis + ' ₼' : '—' }}</span>
              </div>
              <div class="fin-cell">
                <span class="fin-label">{{ 'DASHBOARD.GROSS_PROFIT' | translate }}</span>
                <span class="fin-val muted">{{ fm.gross_profit !== null ? fm.gross_profit + ' ₼' : '—' }}</span>
              </div>
              <div class="fin-cell">
                <span class="fin-label">{{ 'DASHBOARD.GROSS_MARGIN' | translate }}</span>
                <span class="fin-val muted">{{ fm.gross_margin_percent !== null ? fm.gross_margin_percent + '%' : '—' }}</span>
              </div>
            </div>
          </section>
        } @else {
          <section class="mise-card restricted-card" data-testid="finance-restricted-notice">
            <div class="restricted-icon">
              <svg lucideLock [size]="18"></svg>
            </div>
            <div>
              <h3>{{ 'DASHBOARD.FINANCE_RESTRICTED_TITLE' | translate }}</h3>
              <p>{{ 'DASHBOARD.FINANCE_RESTRICTED_DESC' | translate }}</p>
            </div>
          </section>
        }

        <div class="two-col">
          <section class="erp-panel">
            <div class="panel-head">
              <h2>
                <svg lucideTriangleAlert [size]="15"></svg>
                {{ 'DASHBOARD.LOW_STOCK_TITLE' | translate }}
              </h2>
              @if (tenant.hasPermission('inventory.view')) {
                <a routerLink="/inventory/balances" [queryParams]="{ low_stock: 'true' }" class="panel-link" data-testid="dash-low-stock-link">{{ 'NAV.INV_BALANCES' | translate }} →</a>
              }
            </div>
            @if (s.low_stock_items.length) {
              <div class="mise-table-wrap">
                <table class="erp-table">
                  <thead>
                    <tr>
                      <th>{{ 'CATALOG.COL_PRODUCT' | translate }}</th>
                      <th class="num">{{ 'INV.COL_ON_HAND' | translate }}</th>
                      <th class="num">{{ 'INV.COL_MIN' | translate }}</th>
                    </tr>
                  </thead>
                  <tbody>
                    @for (item of s.low_stock_items; track item.row_key) {
                      <tr>
                        <td>
                          <strong>{{ item.product_name }}</strong>
                          <span class="sub mono">{{ item.sku }} · {{ item.warehouse_name }}</span>
                        </td>
                        <td class="num warn-text">{{ item.on_hand_qty | number: '1.0-4' }} {{ item.uom_symbol }}</td>
                        <td class="num muted">{{ item.min_stock_qty | number: '1.0-4' }}</td>
                      </tr>
                    }
                  </tbody>
                </table>
              </div>
            } @else {
              <div class="erp-empty"><p>{{ 'DASHBOARD.LOW_STOCK_EMPTY' | translate }}</p></div>
            }
          </section>

          @if (tenant.hasPermission('purchasing.view')) {
            <section class="erp-panel">
              <div class="panel-head">
                <h2>
                  <svg lucidePackageCheck [size]="15"></svg>
                  {{ 'DASHBOARD.RECENT_RECEIPTS_TITLE' | translate }}
                </h2>
                <a routerLink="/inventory/receipts" class="panel-link">{{ 'NAV.INV_RECEIPTS' | translate }} →</a>
              </div>
              @if (s.recent_receipts.length) {
                <div class="mise-table-wrap">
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
                      @for (r of s.recent_receipts; track r.id) {
                        <tr>
                          <td class="mono">{{ r.number }}</td>
                          <td>{{ r.supplier_name }}</td>
                          <td class="num muted">{{ r.received_at | date: 'dd.MM.yy' }}</td>
                          @if (tenant.hasPermission('finance.view_cost')) {
                            <td class="num">{{ r.total_amount | number: '1.2-2' }} ₼</td>
                          }
                        </tr>
                      }
                    </tbody>
                  </table>
                </div>
              } @else {
                <div class="erp-empty"><p>{{ 'DASHBOARD.RECENT_RECEIPTS_EMPTY' | translate }}</p></div>
              }
            </section>
          }
        </div>

        <div class="two-col">
          @if (tenant.hasPermission('inventory.view')) {
            <section class="erp-panel">
              <div class="panel-head">
                <h2>
                  <svg lucideHistory [size]="15"></svg>
                  {{ 'DASHBOARD.RECENT_MOVEMENTS_TITLE' | translate }}
                </h2>
                <a routerLink="/inventory/movements" class="panel-link">{{ 'NAV.INV_MOVEMENTS' | translate }} →</a>
              </div>
              @if (s.recent_movements.length) {
                <div class="mise-table-wrap">
                  <table class="erp-table">
                    <thead>
                      <tr>
                        <th>{{ 'CATALOG.COL_PRODUCT' | translate }}</th>
                        <th>{{ 'CATALOG.COL_TYPE' | translate }}</th>
                        <th class="num">{{ 'COMMON.QTY' | translate }}</th>
                        @if (tenant.hasPermission('finance.view_cost')) {
                          <th class="num">{{ 'INV.COL_VALUE' | translate }}</th>
                        }
                      </tr>
                    </thead>
                    <tbody>
                      @for (m of s.recent_movements; track m.id) {
                        <tr>
                          <td>
                            <strong>{{ m.product_name }}</strong>
                            <span class="sub mono">{{ m.sku }} · {{ m.reference_code || m.warehouse_name }}</span>
                          </td>
                          <td><span class="mise-badge" [class.mise-badge-teal]="m.direction === 'in'" [class.mise-badge-warm]="m.direction === 'out'">{{ 'MOV.' + m.movement_type | translate }}</span></td>
                          <td class="num">{{ m.direction === 'in' ? '+' : '−' }}{{ m.qty | number: '1.0-4' }}</td>
                          @if (tenant.hasPermission('finance.view_cost')) {
                            <td class="num">{{ m.total_cost | number: '1.2-2' }} ₼</td>
                          }
                        </tr>
                      }
                    </tbody>
                  </table>
                </div>
              } @else {
                <div class="erp-empty"><p>{{ 'DASHBOARD.RECENT_MOVEMENTS_EMPTY' | translate }}</p></div>
              }
            </section>
          }

          @if (tenant.hasPermission('audit.view')) {
            <section class="erp-panel">
              <div class="panel-head">
                <h2>
                  <svg lucideClock [size]="15"></svg>
                  {{ 'DASHBOARD.AUDIT_TITLE' | translate }}
                </h2>
              </div>
              <div class="mise-table-wrap">
                <table class="erp-table">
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
                        <td>{{ log.actor_email || 'system' }}</td>
                        <td class="num muted">{{ log.created_at | date: 'dd.MM HH:mm' }}</td>
                      </tr>
                    }
                  </tbody>
                </table>
              </div>
            </section>
          }
        </div>
      }
    </div>
  `,
  styles: `
    .kpi-strip {
      display: grid;
      grid-template-columns: repeat(4, minmax(0, 1fr));
      gap: 12px;
    }

    .kpi-box {
      background: var(--bg-surface);
      border: 1px solid var(--border-subtle);
      border-radius: var(--radius-md);
      padding: 14px 16px;
      display: flex;
      flex-direction: column;
      gap: 4px;
    }

    .kpi-label {
      font-size: 11.5px;
      font-weight: 600;
      color: var(--text-muted);
    }

    .kpi-val {
      font-family: var(--font-mono);
      font-size: 24px;
      font-weight: 600;
      color: var(--text-primary);
      line-height: 1.2;
    }

    .kpi-val.warn { color: var(--accent-warm); }
    .kpi-val-sm { font-family: var(--font-display); font-size: 19px; font-weight: 600; line-height: 1.3; }
    .kpi-sub { font-size: 11.5px; color: var(--text-secondary); }

    .panel-head {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 10px;
      padding: 12px 16px;
      border-bottom: 1px solid var(--border-subtle);
      background: #fcfbf8;
    }

    .panel-head h2 {
      font-size: 13.5px;
      font-weight: 600;
      display: inline-flex;
      align-items: center;
      gap: 7px;
    }

    .panel-link { font-size: 12px; font-weight: 600; }

    .fin-strip {
      display: grid;
      grid-template-columns: repeat(5, minmax(0, 1fr));
    }

    .fin-cell {
      padding: 14px 16px;
      border-right: 1px solid var(--border-subtle);
      display: flex;
      flex-direction: column;
      gap: 4px;
    }

    .fin-cell:last-child { border-right: none; }
    .fin-live { background: #f6fbf9; }
    .fin-label { font-size: 11.5px; color: var(--text-secondary); font-weight: 500; }
    .fin-val { font-size: 18px; font-weight: 600; }
    .fin-val.accent { color: var(--accent-primary); font-size: 20px; }
    .fin-val.muted { font-size: 13px; color: var(--text-muted); font-weight: 500; }

    .restricted-card {
      display: flex;
      align-items: center;
      gap: 14px;
      background: var(--accent-warm-soft);
      border-color: #f2cfb7;
      padding: 14px 16px;
    }

    .restricted-icon {
      width: 36px;
      height: 36px;
      border-radius: 8px;
      background: rgba(200, 100, 40, 0.14);
      color: var(--accent-warm);
      display: grid;
      place-items: center;
      flex-shrink: 0;
    }

    .restricted-card h3 { font-size: 14px; margin-bottom: 2px; }
    .restricted-card p { margin: 0; font-size: 12.5px; color: var(--text-secondary); }

    .two-col {
      display: grid;
      grid-template-columns: repeat(auto-fit, minmax(460px, 1fr));
      gap: 14px;
    }

    .warn-text { color: var(--accent-warm); font-weight: 600; }
    .muted { color: var(--text-muted); }

    @media (max-width: 1024px) {
      .kpi-strip { grid-template-columns: repeat(2, minmax(0, 1fr)); }
      .fin-strip { grid-template-columns: repeat(2, minmax(0, 1fr)); }
      .two-col { grid-template-columns: 1fr; }
    }
  `,
})
export class DashboardComponent {
  private readonly api = inject(ApiService);
  readonly tenant = inject(TenantService);
  readonly i18n = inject(I18nService);

  readonly loading = signal(false);
  readonly summary = signal<DashboardSummary | null>(null);
  readonly auditLogs = signal<AuditLogItem[]>([]);

  constructor() {
    effect(() => {
      const branch = this.tenant.activeBranch();
      if (!branch) return;
      this.loading.set(true);
      this.api.getDashboardSummary(branch.id).subscribe({
        next: (data) => {
          this.summary.set(data);
          this.loading.set(false);
        },
        error: () => {
          this.summary.set(null);
          this.loading.set(false);
        },
      });
      if (this.tenant.hasPermission('audit.view')) {
        this.api.getAuditLogs(branch.id, 8).subscribe({
          next: (logs) => this.auditLogs.set(logs),
          error: () => this.auditLogs.set([]),
        });
      } else {
        this.auditLogs.set([]);
      }
    });
  }
}
