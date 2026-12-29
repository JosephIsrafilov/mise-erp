import { Component, computed, effect, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { RouterLink } from '@angular/router';
import { TranslatePipe } from '@ngx-translate/core';

import { ErpApiService } from '../../core/erp-api.service';
import { I18nService } from '../../core/i18n.service';
import { RestaurantApiService } from '../../core/restaurant-api.service';
import { CopilotResponse, ForecastItem, MenuMatrixItem, RadarAlert } from '../../core/restaurant.models';
import { TenantService } from '../../core/tenant.service';

@Component({
  selector: 'mise-intelligence',
  standalone: true,
  imports: [FormsModule, RouterLink, TranslatePipe],
  template: `
    <div class="erp-page fade-in" data-testid="intelligence-page">
      <div class="erp-header">
        <div>
          <h1>{{ 'INTEL.TITLE' | translate }}</h1>
          <p class="text-muted">{{ tenant.activeBranch()?.name }}</p>
        </div>
        <div class="tab-bar">
          <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" [class.active-tab]="tab() === 'radar'" (click)="tab.set('radar')" data-testid="intel-tab-radar">
            🛡 {{ 'INTEL.TAB_RADAR' | translate }} ({{ alerts().length }})
          </button>
          <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" [class.active-tab]="tab() === 'forecast'" (click)="tab.set('forecast')" data-testid="intel-tab-forecast">
            📦 {{ 'INTEL.TAB_FORECAST' | translate }}
          </button>
          <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" [class.active-tab]="tab() === 'matrix'" (click)="tab.set('matrix')" data-testid="intel-tab-matrix">
            📊 {{ 'INTEL.TAB_MATRIX' | translate }}
          </button>
          <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" [class.active-tab]="tab() === 'copilot'" (click)="tab.set('copilot')" data-testid="intel-tab-copilot">
            ✨ {{ 'INTEL.TAB_COPILOT' | translate }}
          </button>
        </div>
      </div>

      @if (msg()) {
        <div class="mise-alert mise-alert-success">{{ msg() }}</div>
      }

      @if (tab() === 'radar') {
        @if (alerts().length === 0) {
          <div class="erp-panel erp-empty">{{ 'INTEL.NO_ALERTS' | translate }}</div>
        } @else {
          <div class="alert-list">
            @for (a of alerts(); track $index) {
              <a [routerLink]="a.route" class="erp-panel alert-row" [class.sev-high]="a.severity === 'high'">
                <div>
                  <div class="ar-title">{{ a.title }}</div>
                  <div class="ar-detail text-muted">{{ a.detail }}</div>
                </div>
                <span class="mise-badge" [class.mise-badge-danger]="a.severity === 'high'" [class.mise-badge-warm]="a.severity !== 'high'">
                  {{ a.severity }}
                </span>
              </a>
            }
          </div>
        }
      } @else if (tab() === 'forecast') {
        <section class="erp-panel">
          <div class="panel-head">
            <h2>{{ 'INTEL.FORECAST_TITLE' | translate }}</h2>
            <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" [disabled]="forecast().length === 0" (click)="createDraftPo()" data-testid="forecast-create-po-btn">
              {{ 'INTEL.CREATE_DRAFT_PO' | translate }}
            </button>
          </div>
          <div class="mise-table-wrap">
            <table class="erp-table">
              <thead>
                <tr>
                  <th>{{ 'INTEL.COL_ITEM' | translate }}</th>
                  <th class="num">{{ 'INTEL.COL_AVAIL' | translate }}</th>
                  <th class="num">{{ 'INTEL.COL_DAILY' | translate }}</th>
                  <th class="num">{{ 'INTEL.COL_ORDER' | translate }}</th>
                </tr>
              </thead>
              <tbody>
                @for (f of forecast(); track f.variant_id) {
                  <tr>
                    <td><strong>{{ f.product_name }}</strong> <span class="mono text-muted">{{ f.sku }}</span></td>
                    <td class="num">{{ f.available_qty }} {{ f.uom_symbol }}</td>
                    <td class="num">{{ f.daily_usage_est }}</td>
                    <td class="num"><strong>{{ f.suggested_order_qty }} {{ f.uom_symbol }}</strong></td>
                  </tr>
                }
              </tbody>
            </table>
          </div>
        </section>
      } @else if (tab() === 'matrix') {
        <div class="bcg-cards">
          <div class="erp-panel bcg-box bcg-star">
            <div class="bcg-cnt tabular">{{ bcgCounts().star }}</div>
            <div class="bcg-lbl">⭐ {{ 'INTEL.BCG_STAR' | translate }}</div>
          </div>
          <div class="erp-panel bcg-box bcg-plowhorse">
            <div class="bcg-cnt tabular">{{ bcgCounts().plowhorse }}</div>
            <div class="bcg-lbl">🐎 {{ 'INTEL.BCG_PLOWHORSE' | translate }}</div>
          </div>
          <div class="erp-panel bcg-box bcg-puzzle">
            <div class="bcg-cnt tabular">{{ bcgCounts().puzzle }}</div>
            <div class="bcg-lbl">🧩 {{ 'INTEL.BCG_PUZZLE' | translate }}</div>
          </div>
          <div class="erp-panel bcg-box bcg-dog">
            <div class="bcg-cnt tabular">{{ bcgCounts().dog }}</div>
            <div class="bcg-lbl">🐕 {{ 'INTEL.BCG_DOG' | translate }}</div>
          </div>
        </div>
        <section class="erp-panel">
          <div class="mise-table-wrap">
            <table class="erp-table">
              <thead>
                <tr>
                  <th>{{ 'INTEL.COL_DISH' | translate }}</th>
                  <th class="num">{{ 'INTEL.COL_SOLD' | translate }}</th>
                  <th class="num">{{ 'INTEL.COL_REVENUE' | translate }}</th>
                  <th class="num">{{ 'INTEL.COL_PROFIT' | translate }}</th>
                  <th class="num">{{ 'INTEL.COL_MARGIN' | translate }}</th>
                  <th>{{ 'INTEL.COL_CLASS' | translate }}</th>
                </tr>
              </thead>
              <tbody>
                @for (m of matrix(); track m.product_id) {
                  <tr>
                    <td><strong>{{ m.product_name }}</strong></td>
                    <td class="num">{{ m.qty_sold }}</td>
                    <td class="num">{{ m.revenue }} ₼</td>
                    <td class="num">{{ m.gross_profit }} ₼</td>
                    <td class="num">{{ m.margin_percent ?? '—' }}%</td>
                    <td><span class="mise-badge" [class.mise-badge-teal]="m.quadrant === 'star'" [class.mise-badge-info]="m.quadrant === 'puzzle'" [class.mise-badge-warm]="m.quadrant === 'plowhorse'" [class.mise-badge-danger]="m.quadrant === 'dog'">{{ m.quadrant }}</span></td>
                  </tr>
                }
              </tbody>
            </table>
          </div>
        </section>
      } @else {
        <section class="erp-panel copilot-box" data-testid="copilot-panel">
          <div class="cp-head">
            <h2>✨ {{ 'INTEL.COPILOT_TITLE' | translate }}</h2>
            <span class="mise-badge mise-badge-warm">{{ 'AI.STUB_BADGE' | translate }}</span>
          </div>
          <div class="cp-prompts">
            <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="askKey('INTEL.PROMPT_REV')">{{ 'INTEL.PROMPT_REV' | translate }}</button>
            <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="askKey('INTEL.PROMPT_ALERTS')">{{ 'INTEL.PROMPT_ALERTS' | translate }}</button>
            <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="askKey('INTEL.PROMPT_SKEWER')">{{ 'INTEL.PROMPT_SKEWER' | translate }}</button>
          </div>
          <form (ngSubmit)="ask(question)" class="cp-form">
            <input class="mise-input" [(ngModel)]="question" name="q" [placeholder]="'INTEL.COPILOT_PLACEHOLDER' | translate" data-testid="copilot-input" />
            <button type="submit" class="mise-btn mise-btn-primary" data-testid="copilot-ask-btn">{{ 'INTEL.ASK' | translate }}</button>
          </form>
          @if (copilotRes(); as res) {
            <div class="cp-answer" data-testid="copilot-answer">
              <p>{{ res.answer }}</p>
              <div class="cp-links">
                @for (lk of res.links; track lk.route) {
                  <a [routerLink]="lk.route" class="mise-btn mise-btn-secondary erp-btn-sm">{{ lk.label }} →</a>
                }
              </div>
            </div>
          }
        </section>
      }
    </div>
  `,
  styles: `
    .tab-bar { display: flex; gap: 6px; flex-wrap: wrap; }
    .active-tab { border-color: var(--accent-primary); box-shadow: 0 0 0 2px rgba(14,124,102,0.2); }
    .alert-list { display: flex; flex-direction: column; gap: 10px; }
    .alert-row { padding: 14px 16px; display: flex; justify-content: space-between; align-items: center; text-decoration: none; color: inherit; border-left: 4px solid #f59e0b; }
    .alert-row.sev-high { border-left-color: #dc2626; }
    .ar-title { font-weight: 700; font-size: 14px; }
    .ar-detail { font-size: 12.5px; }
    .bcg-cards { display: grid; grid-template-columns: repeat(auto-fit, minmax(180px, 1fr)); gap: 10px; }
    .bcg-box { padding: 14px; border-top: 3px solid var(--border-subtle); }
    .bcg-star { border-top-color: #0e7c66; }
    .bcg-plowhorse { border-top-color: #d97706; }
    .bcg-puzzle { border-top-color: #2563eb; }
    .bcg-dog { border-top-color: #dc2626; }
    .bcg-cnt { font-size: 26px; font-weight: 800; }
    .bcg-lbl { font-size: 12.5px; color: var(--text-secondary); margin-top: 4px; }
    .copilot-box { padding: 18px; display: flex; flex-direction: column; gap: 12px; }
    .cp-head { display: flex; justify-content: space-between; align-items: center; gap: 8px; flex-wrap: wrap; }
    .cp-head h2 { margin: 0; font-size: 16px; }
    .cp-prompts { display: flex; gap: 8px; flex-wrap: wrap; }
    .cp-form { display: flex; gap: 8px; }
    .cp-answer { padding: 14px; border-radius: 10px; background: var(--accent-primary-soft); border: 1px solid #a7f3d0; }
    .cp-answer p { margin: 0 0 10px; font-size: 14.5px; font-weight: 500; }
    .cp-links { display: flex; gap: 8px; flex-wrap: wrap; }
  `,
})
export class IntelligenceComponent {
  readonly tenant = inject(TenantService);
  private readonly restApi = inject(RestaurantApiService);
  private readonly erpApi = inject(ErpApiService);
  private readonly i18n = inject(I18nService);

  readonly tab = signal<'radar' | 'forecast' | 'matrix' | 'copilot'>('radar');
  readonly alerts = signal<RadarAlert[]>([]);
  readonly forecast = signal<ForecastItem[]>([]);
  readonly matrix = signal<MenuMatrixItem[]>([]);
  readonly copilotRes = signal<CopilotResponse | null>(null);
  readonly msg = signal('');
  question = '';

  readonly bcgCounts = computed(() => {
    const out = { star: 0, plowhorse: 0, puzzle: 0, dog: 0 };
    for (const m of this.matrix()) {
      out[m.quadrant] = (out[m.quadrant] ?? 0) + 1;
    }
    return out;
  });

  constructor() {
    effect(() => {
      const b = this.tenant.activeBranch();
      if (!b) return;
      this.restApi.getAlerts(b.id).subscribe({ next: (r) => this.alerts.set(r.alerts), error: () => undefined });
      this.restApi.getForecast(b.id, 3).subscribe({ next: (r) => this.forecast.set(r.items), error: () => undefined });
      if (this.tenant.hasPermission('finance.view_cost')) {
        this.restApi.getMenuMatrix(b.id).subscribe({ next: (r) => this.matrix.set(r.items), error: () => undefined });
      }
    });
  }

  askKey(key: string): void {
    const map: Record<string, string> = {
      'INTEL.PROMPT_REV': 'Какая сегодня выручка и маржа?',
      'INTEL.PROMPT_ALERTS': 'Какие отмены и алерты?',
      'INTEL.PROMPT_SKEWER': 'Сколько осталось мяса на вертеле?',
    };
    this.ask(map[key] ?? key);
  }

  ask(q: string): void {
    const b = this.tenant.activeBranch();
    if (!b || !q.trim()) return;
    this.question = q;
    this.restApi.askCopilot({ branch_id: b.id, question: q, lang: this.i18n.currentLang() }).subscribe({
      next: (res) => this.copilotRes.set(res),
      error: () => undefined,
    });
  }

  createDraftPo(): void {
    const b = this.tenant.activeBranch();
    const items = this.forecast();
    const whId = b?.warehouses?.[0]?.id;
    if (!b || !whId || items.length === 0 || !items[0].supplier_id) return;
    this.erpApi
      .createPurchaseOrder({
        supplier: items[0].supplier_id,
        warehouse: whId,
        notes: 'Auto-created from Mise Procurement Forecast',
        lines: items.map((it) => ({
          variant: it.variant_id,
          ordered_qty: it.suggested_order_qty,
          unit_price: it.est_unit_cost ?? '0.00',
        })),
      })
      .subscribe({
        next: (po) => this.msg.set(`PO ${po.number} created!`),
        error: () => undefined,
      });
  }
}
