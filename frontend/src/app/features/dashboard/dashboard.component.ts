import { DatePipe } from '@angular/common';
import { Component, effect, inject, signal } from '@angular/core';
import { RouterLink } from '@angular/router';
import {
  LucideClock,
  LucideLayers,
  LucideLock,
  LucideSlidersHorizontal,
  LucideStore,
  LucideTag,
  LucideWarehouse,
} from '@lucide/angular';
import { TranslatePipe } from '@ngx-translate/core';

import { ApiService } from '../../core/api.service';
import { I18nService } from '../../core/i18n.service';
import { AuditLogItem, CategoryConfig, DashboardSummary } from '../../core/models';
import { TenantService } from '../../core/tenant.service';

@Component({
  selector: 'mise-dashboard',
  standalone: true,
  imports: [
    RouterLink,
    DatePipe,
    TranslatePipe,
    LucideStore,
    LucideLayers,
    LucideWarehouse,
    LucideTag,
    LucideLock,
    LucideClock,
    LucideSlidersHorizontal,
  ],
  template: `
    <div class="page fade-in">
      <div class="page-head">
        <div>
          <h1>{{ 'DASHBOARD.TITLE' | translate }}</h1>
          <p>{{ 'DASHBOARD.SUBTITLE' | translate }}</p>
        </div>
        @if (tenant.hasPermission('profile.manage')) {
          <a routerLink="/profile" class="mise-btn mise-btn-secondary">
            <svg lucideSlidersHorizontal [size]="16"></svg>
            {{ 'DASHBOARD.CONFIGURE_PROFILE' | translate }}
          </a>
        }
      </div>

      @if (summary(); as s) {
        <section class="kpi-grid">
          <div class="mise-card kpi">
            <div class="kpi-top">
              <span>{{ 'DASHBOARD.KPI_MODE' | translate }}</span>
              <svg lucideStore [size]="17"></svg>
            </div>
            <div class="kpi-val" data-testid="dash-mode">
              {{ s.business_profile ? ('MODES.' + s.business_profile.mode | translate) : '—' }}
            </div>
            <div class="kpi-meta">{{ s.branch.name }}</div>
          </div>

          <div class="mise-card kpi">
            <div class="kpi-top">
              <span>{{ 'DASHBOARD.KPI_TEMPLATE' | translate }}</span>
              <svg lucideLayers [size]="17"></svg>
            </div>
            <div class="kpi-val" data-testid="dash-template">
              {{ s.business_profile ? i18n.pick(s.business_profile.template_labels, s.business_profile.template_code) : '—' }}
            </div>
            <div class="kpi-meta mono">{{ s.business_profile?.template_code }}</div>
          </div>

          <div class="mise-card kpi">
            <div class="kpi-top">
              <span>{{ 'DASHBOARD.KPI_WAREHOUSES' | translate }}</span>
              <svg lucideWarehouse [size]="17"></svg>
            </div>
            <div class="kpi-val mono">{{ s.warehouses_count }}</div>
            <div class="kpi-meta">{{ s.company.name }}</div>
          </div>

          <div class="mise-card kpi">
            <div class="kpi-top">
              <span>{{ 'DASHBOARD.KPI_CATEGORIES' | translate }}</span>
              <svg lucideTag [size]="17"></svg>
            </div>
            <div class="kpi-val mono" data-testid="dash-categories-count">{{ s.categories_count }}</div>
            <div class="kpi-meta">{{ 'DASHBOARD.KPI_ROLES' | translate }}:
              @for (r of s.active_roles; track r) {
                <strong>{{ 'ROLES.' + r | translate }}</strong>
              }
            </div>
          </div>
        </section>

        @if (s.financial_access_granted && s.financial_metrics; as fm) {
          <section class="mise-card finance-card" data-testid="finance-metrics-panel">
            <div class="section-head">
              <h2>{{ 'DASHBOARD.FINANCE_TITLE' | translate }}</h2>
              <span class="mise-badge mise-badge-teal">{{ 'DASHBOARD.FINANCE_SYNTHETIC' | translate }}</span>
            </div>
            <div class="finance-grid">
              <div class="fin-cell">
                <span class="fin-label">{{ 'DASHBOARD.NET_SALES' | translate }}</span>
                <span class="fin-value mono">{{ fm.net_sales }} ₼</span>
              </div>
              <div class="fin-cell">
                <span class="fin-label">{{ 'DASHBOARD.COST_BASIS' | translate }}</span>
                <span class="fin-value mono">{{ fm.cost_basis }} ₼</span>
              </div>
              <div class="fin-cell">
                <span class="fin-label">{{ 'DASHBOARD.GROSS_PROFIT' | translate }}</span>
                <span class="fin-value mono accent">{{ fm.gross_profit }} ₼</span>
              </div>
              <div class="fin-cell">
                <span class="fin-label">{{ 'DASHBOARD.GROSS_MARGIN' | translate }}</span>
                <span class="fin-value mono">{{ fm.gross_margin_percent }}%</span>
              </div>
            </div>
          </section>
        } @else {
          <section class="mise-card restricted-card" data-testid="finance-restricted-notice">
            <div class="restricted-icon">
              <svg lucideLock [size]="20"></svg>
            </div>
            <div>
              <h3>{{ 'DASHBOARD.FINANCE_RESTRICTED_TITLE' | translate }}</h3>
              <p>{{ 'DASHBOARD.FINANCE_RESTRICTED_DESC' | translate }}</p>
            </div>
          </section>
        }

        <div class="split-grid">
          <section class="mise-card">
            <div class="section-head">
              <h2>{{ 'DASHBOARD.CATEGORIES_TITLE' | translate }}</h2>
            </div>
            @if (categories().length) {
              <div class="cat-list">
                @for (cat of categories(); track cat.id) {
                  <div class="cat-row">
                    <div>
                      <div class="cat-name">{{ i18n.pick(cat.name_i18n, cat.code) }}</div>
                      <div class="cat-code mono">{{ cat.code }}</div>
                    </div>
                    <span class="mise-badge mise-badge-neutral">{{ 'MODES.' + cat.applies_to_mode | translate }}</span>
                  </div>
                }
              </div>
            } @else {
              <p class="empty-copy">{{ 'DASHBOARD.CATEGORIES_EMPTY' | translate }}</p>
            }
          </section>

          @if (tenant.hasPermission('audit.view')) {
            <section class="mise-card">
              <div class="section-head">
                <h2>
                  <svg lucideClock [size]="17" class="inline-icon"></svg>
                  {{ 'DASHBOARD.AUDIT_TITLE' | translate }}
                </h2>
              </div>
              <div class="mise-table-wrap">
                <table class="mise-table">
                  <thead>
                    <tr>
                      <th>{{ 'DASHBOARD.AUDIT_ACTION' | translate }}</th>
                      <th>{{ 'DASHBOARD.AUDIT_ACTOR' | translate }}</th>
                      <th>{{ 'DASHBOARD.AUDIT_TIME' | translate }}</th>
                    </tr>
                  </thead>
                  <tbody>
                    @for (log of auditLogs(); track log.id) {
                      <tr>
                        <td class="mono">{{ log.action }}</td>
                        <td>{{ log.actor_email || 'system' }}</td>
                        <td class="mono muted">{{ log.created_at | date: 'dd.MM HH:mm' }}</td>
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
    .page {
      display: flex;
      flex-direction: column;
      gap: 20px;
    }

    .page-head {
      display: flex;
      align-items: flex-end;
      justify-content: space-between;
      gap: 16px;
      flex-wrap: wrap;
    }

    .page-head h1 {
      font-size: 26px;
      margin-bottom: 4px;
    }

    .page-head p {
      margin: 0;
      color: var(--text-secondary);
    }

    .kpi-grid {
      display: grid;
      grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
      gap: 14px;
    }

    .kpi {
      display: flex;
      flex-direction: column;
      gap: 8px;
    }

    .kpi-top {
      display: flex;
      align-items: center;
      justify-content: space-between;
      color: var(--text-muted);
      font-size: 12px;
      font-weight: 600;
    }

    .kpi-val {
      font-family: var(--font-display);
      font-size: 22px;
      font-weight: 700;
      color: var(--text-primary);
    }

    .kpi-meta {
      font-size: 12px;
      color: var(--text-secondary);
    }

    .section-head {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 12px;
      margin-bottom: 16px;
    }

    .section-head h2 {
      font-size: 16px;
      display: inline-flex;
      align-items: center;
      gap: 8px;
    }

    .finance-grid {
      display: grid;
      grid-template-columns: repeat(auto-fit, minmax(170px, 1fr));
      gap: 12px;
    }

    .fin-cell {
      background: var(--bg-canvas);
      border: 1px solid var(--border-subtle);
      border-radius: 10px;
      padding: 14px 16px;
      display: flex;
      flex-direction: column;
      gap: 4px;
    }

    .fin-label {
      font-size: 12px;
      color: var(--text-secondary);
      font-weight: 500;
    }

    .fin-value {
      font-size: 22px;
      font-weight: 600;
      color: var(--text-primary);
    }

    .fin-value.accent {
      color: var(--accent-primary);
    }

    .restricted-card {
      display: flex;
      align-items: center;
      gap: 16px;
      background: var(--accent-warm-soft);
      border-color: #f2cfb7;
    }

    .restricted-icon {
      width: 42px;
      height: 42px;
      border-radius: 10px;
      background: rgba(200, 100, 40, 0.14);
      color: var(--accent-warm);
      display: grid;
      place-items: center;
      flex-shrink: 0;
    }

    .restricted-card h3 {
      font-size: 15px;
      margin-bottom: 3px;
    }

    .restricted-card p {
      margin: 0;
      font-size: 13px;
      color: var(--text-secondary);
    }

    .split-grid {
      display: grid;
      grid-template-columns: repeat(auto-fit, minmax(340px, 1fr));
      gap: 16px;
    }

    .cat-list {
      display: flex;
      flex-direction: column;
      gap: 8px;
    }

    .cat-row {
      display: flex;
      align-items: center;
      justify-content: space-between;
      padding: 10px 12px;
      border: 1px solid var(--border-subtle);
      border-radius: 8px;
      background: var(--bg-canvas);
    }

    .cat-name {
      font-weight: 600;
      font-size: 13.5px;
    }

    .cat-code {
      font-size: 11.5px;
      color: var(--text-muted);
    }

    .muted {
      color: var(--text-muted);
    }

    .empty-copy {
      color: var(--text-muted);
      margin: 0;
    }
  `,
})
export class DashboardComponent {
  private readonly api = inject(ApiService);
  readonly tenant = inject(TenantService);
  readonly i18n = inject(I18nService);

  readonly summary = signal<DashboardSummary | null>(null);
  readonly categories = signal<CategoryConfig[]>([]);
  readonly auditLogs = signal<AuditLogItem[]>([]);

  constructor() {
    effect(() => {
      const branch = this.tenant.activeBranch();
      if (!branch) return;
      this.api.getDashboardSummary(branch.id).subscribe({
        next: (data) => this.summary.set(data),
        error: () => this.summary.set(null),
      });
      this.api.getCategories(branch.id).subscribe({
        next: (items) => this.categories.set(items),
        error: () => this.categories.set([]),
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
