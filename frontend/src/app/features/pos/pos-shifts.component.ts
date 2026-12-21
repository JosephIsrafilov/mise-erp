import { Component, effect, inject, signal } from '@angular/core';
import { LucideTriangleAlert } from '@lucide/angular';
import { TranslatePipe, TranslateService } from '@ngx-translate/core';

import { formatDateTime, formatMoney, parseApiError } from '../../core/format';
import { I18nService } from '../../core/i18n.service';
import { PosApiService } from '../../core/pos-api.service';
import { PosShift } from '../../core/pos.models';
import { TenantService } from '../../core/tenant.service';

@Component({
  selector: 'mise-pos-shifts',
  standalone: true,
  imports: [TranslatePipe, LucideTriangleAlert],
  template: `
    <div class="erp-page fade-in">
      <div class="erp-header">
        <div>
          <h1>{{ 'POS.SHIFTS_TITLE' | translate }}</h1>
          <p>{{ 'POS.SHIFTS_SUBTITLE' | translate }}</p>
        </div>
      </div>

      @if (errorMsg()) {
        <div class="mise-alert mise-alert-danger" role="alert">
          <svg lucideTriangleAlert [size]="16"></svg>
          <span>{{ errorMsg() }}</span>
        </div>
      }

      <section class="erp-panel">
        @if (shifts().length === 0) {
          <div class="erp-empty"><p>{{ 'POS.EMPTY_SHIFTS' | translate }}</p></div>
        } @else {
          <div class="mise-table-wrap">
            <table class="erp-table" data-testid="shifts-table">
              <thead>
                <tr>
                  <th>{{ 'POS.SHIFT_NUMBER' | translate }}</th>
                  <th>{{ 'POS.SELECT_REGISTER' | translate }}</th>
                  <th>{{ 'POS.CASHIER' | translate }}</th>
                  <th>{{ 'COMMON.STATUS' | translate }}</th>
                  <th class="num">{{ 'DASHBOARD.SALES_NET' | translate }}</th>
                  <th class="num">{{ 'POS.EXPECTED_CASH' | translate }}</th>
                  <th class="num">{{ 'POS.COUNTED_CASH' | translate }}</th>
                  <th class="num">{{ 'POS.DISCREPANCY' | translate }}</th>
                  <th class="num">{{ 'COMMON.DATE' | translate }}</th>
                </tr>
              </thead>
              <tbody>
                @for (sh of shifts(); track sh.id) {
                  <tr>
                    <td class="mono"><strong>{{ sh.number }}</strong></td>
                    <td>{{ sh.register_name }}</td>
                    <td>{{ sh.opened_by_name }}</td>
                    <td>
                      <span class="mise-badge" [class.mise-badge-teal]="sh.status === 'open'" [class.mise-badge-neutral]="sh.status === 'closed'">
                        {{ 'STATUS.' + sh.status | translate }}
                      </span>
                    </td>
                    <td class="num"><strong>{{ money(sh.net_sales) }}</strong></td>
                    <td class="num">{{ money(sh.expected_cash) }}</td>
                    <td class="num">{{ sh.counted_cash ? money(sh.counted_cash) : '—' }}</td>
                    <td class="num" [class.text-warn]="hasDisc(sh.cash_discrepancy)">
                      {{ sh.cash_discrepancy ? money(sh.cash_discrepancy) : '—' }}
                      @if (sh.discrepancy_note) { <div class="sub">{{ sh.discrepancy_note }}</div> }
                    </td>
                    <td class="num text-muted">{{ dt(sh.opened_at) }}</td>
                  </tr>
                }
              </tbody>
            </table>
          </div>
        }
      </section>
    </div>
  `,
  styles: `
    .sub { font-size: 11px; color: var(--text-muted); }
    .text-warn { color: #b45309; font-weight: 700; }
  `,
})
export class PosShiftsComponent {
  private readonly posApi = inject(PosApiService);
  private readonly tr = inject(TranslateService);
  readonly tenant = inject(TenantService);
  readonly i18n = inject(I18nService);

  readonly shifts = signal<PosShift[]>([]);
  readonly errorMsg = signal('');

  constructor() {
    effect(() => {
      const b = this.tenant.activeBranch();
      if (!b) return;
      this.posApi.getShifts({ branch_id: b.id, page_size: 40 }).subscribe({
        next: (res) => this.shifts.set(res.results),
        error: (err) => this.errorMsg.set(parseApiError(err, this.tr.instant('COMMON.ERROR_GENERIC'), this.tr.instant('COMMON.NETWORK_ERROR')).message),
      });
    });
  }

  hasDisc(v: string | null): boolean {
    return v !== null && Number(v) !== 0;
  }

  money(v: string | null | undefined): string {
    return formatMoney(v, this.i18n.currentLang());
  }

  dt(v: string | null | undefined): string {
    return formatDateTime(v, this.i18n.currentLang());
  }
}
