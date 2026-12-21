import { Component, effect, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { LucideRotateCcw, LucideSearch, LucideTriangleAlert, LucideX } from '@lucide/angular';
import { TranslatePipe, TranslateService } from '@ngx-translate/core';

import { formatDateTime, formatMoney, formatQty, parseApiError } from '../../core/format';
import { I18nService } from '../../core/i18n.service';
import { PosApiService } from '../../core/pos-api.service';
import { PosRefund, PosSale } from '../../core/pos.models';
import { TenantService } from '../../core/tenant.service';

function genKey(prefix: string): string {
  const rand = typeof crypto !== 'undefined' && crypto.randomUUID
    ? crypto.randomUUID()
    : `${Date.now()}-${Math.random().toString(16).slice(2)}`;
  return `${prefix}-${rand}`;
}

@Component({
  selector: 'mise-pos-receipts',
  standalone: true,
  imports: [FormsModule, TranslatePipe, LucideSearch, LucideRotateCcw, LucideTriangleAlert, LucideX],
  template: `
    <div class="erp-page fade-in">
      <div class="erp-header">
        <div>
          <h1>{{ 'POS.RECEIPTS_TITLE' | translate }}</h1>
          <p>{{ 'POS.RECEIPTS_SUBTITLE' | translate }}</p>
        </div>
        <span class="sim-pill">{{ 'POS.SIMULATED_BADGE' | translate }}</span>
      </div>

      @if (toastMsg()) {
        <div class="mise-alert mise-alert-success" role="status" data-testid="receipts-toast">{{ toastMsg() }}</div>
      }
      @if (errorMsg()) {
        <div class="mise-alert mise-alert-danger" role="alert" data-testid="receipts-error">
          <div class="mise-alert-body">
            <svg lucideTriangleAlert [size]="16" style="flex-shrink:0"></svg>
            <span>{{ errorMsg() }}</span>
          </div>
          <button type="button" class="mise-btn mise-btn-ghost erp-btn-sm" (click)="errorMsg.set('')">
            <svg lucideX [size]="14"></svg>
          </button>
        </div>
      }

      <div class="split-layout">
        <section class="erp-panel">
          <div class="erp-toolbar">
            <div class="erp-search">
              <svg lucideSearch [size]="15"></svg>
              <input
                class="mise-input"
                [placeholder]="'POS.RECEIPTS_SEARCH' | translate"
                [(ngModel)]="search"
                (keyup.enter)="reload()"
                data-testid="receipts-search-input"
              />
            </div>
            <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="reload()">
              {{ 'COMMON.SEARCH' | translate }}
            </button>
          </div>

          @if (sales().length === 0) {
            <div class="erp-empty"><p>{{ 'POS.EMPTY_RECEIPTS' | translate }}</p></div>
          } @else {
            <div class="mise-table-wrap">
              <table class="erp-table" data-testid="receipts-table">
                <thead>
                  <tr>
                    <th>{{ 'INV.COL_DOC' | translate }}</th>
                    <th>{{ 'POS.CASHIER' | translate }}</th>
                    <th>{{ 'COMMON.STATUS' | translate }}</th>
                    <th class="num">{{ 'COMMON.TOTAL' | translate }}</th>
                    <th class="num">{{ 'COMMON.DATE' | translate }}</th>
                    <th></th>
                  </tr>
                </thead>
                <tbody>
                  @for (s of sales(); track s.id) {
                    <tr>
                      <td class="mono"><strong>{{ s.number }}</strong><div class="sub">{{ s.shift_number }}</div></td>
                      <td>{{ s.cashier_name }}</td>
                      <td>
                        <span class="mise-badge"
                          [class.mise-badge-teal]="s.status === 'completed'"
                          [class.mise-badge-warm]="s.status === 'partially_paid'"
                          [class.mise-badge-neutral]="s.status === 'draft' || s.status === 'cancelled'">
                          {{ 'STATUS.' + s.status | translate }}
                        </span>
                      </td>
                      <td class="num"><strong>{{ money(s.total_amount) }}</strong></td>
                      <td class="num text-muted">{{ dt(s.completed_at || s.created_at) }}</td>
                      <td>
                        <button
                          type="button"
                          class="mise-btn mise-btn-secondary erp-btn-sm"
                          (click)="selectSale(s)"
                          [attr.data-testid]="'open-receipt-' + s.number"
                        >
                          <svg lucideRotateCcw [size]="14"></svg>
                          {{ 'COMMON.DETAILS' | translate }}
                        </button>
                      </td>
                    </tr>
                  }
                </tbody>
              </table>
            </div>
          }
        </section>

        @if (selected(); as sale) {
          <section class="erp-panel detail-card" data-testid="receipt-refund-panel">
            <div class="panel-head">
              <h2>{{ 'POS.REFUND_TITLE' | translate }} · <span class="mono">{{ sale.number }}</span></h2>
              <button type="button" class="mise-btn mise-btn-ghost erp-btn-sm" (click)="selected.set(null)">
                <svg lucideX [size]="15"></svg>
              </button>
            </div>
            <div class="detail-meta">
              <span>{{ 'POS.PAID_CASH' | translate }}: <strong class="tabular">{{ money(sale.paid_cash) }}</strong></span>
              <span>{{ 'POS.PAID_CARD' | translate }}: <strong class="tabular">{{ money(sale.paid_card) }}</strong></span>
              <span>{{ 'DASHBOARD.SALES_REFUNDS' | translate }}: <strong class="tabular">{{ money(sale.refunded_total) }}</strong></span>
            </div>

            <div class="refund-lines">
              @for (ln of sale.lines; track ln.id) {
                <div class="rf-line">
                  <div>
                    <strong>{{ ln.variant_name || ln.product_name }}</strong>
                    <div class="sub mono">{{ ln.sku }} · {{ money(ln.unit_price) }} · {{ 'POS.QTY_REFUNDABLE' | translate: { qty: qty(ln.refundable_qty) } }}</div>
                  </div>
                  @if (sale.status === 'completed' && num(ln.refundable_qty) > 0) {
                    <input
                      class="mise-input tabular rf-qty-input"
                      type="text"
                      inputmode="decimal"
                      [ngModel]="refundQtys[ln.id] || ''"
                      (ngModelChange)="refundQtys[ln.id] = $event"
                      [attr.data-testid]="'refund-qty-' + ln.sku"
                      placeholder="0"
                    />
                  }
                </div>
              }
            </div>

            @if (sale.status === 'completed' && canRefundAny(sale)) {
              <div class="rf-form">
                <label class="mise-label" for="rf-method">{{ 'POS.REFUND_METHOD' | translate }}</label>
                <select id="rf-method" class="mise-select" [(ngModel)]="refundMethod" data-testid="refund-method-select">
                  <option value="cash">{{ 'POS.METHOD_CASH' | translate }}</option>
                  <option value="card">{{ 'POS.METHOD_CARD' | translate }}</option>
                </select>
                <label class="mise-label" for="rf-reason">{{ 'POS.REFUND_REASON' | translate }}</label>
                <input id="rf-reason" class="mise-input" [(ngModel)]="refundReason" data-testid="refund-reason-input" />
                <button
                  type="button"
                  class="mise-btn mise-btn-primary"
                  [disabled]="busy()"
                  (click)="submitRefund(sale)"
                  data-testid="refund-submit-btn"
                >
                  {{ (canApprove() ? 'POS.REFUND_SUBMIT_APPROVE' : 'POS.REFUND_SUBMIT_REQUEST') | translate }}
                </button>
              </div>
            }
          </section>
        }
      </div>

      <!-- Refund Log -->
      <section class="erp-panel">
        <div class="panel-head">
          <h2>{{ 'POS.REFUNDS_LOG' | translate }}</h2>
        </div>
        @if (refunds().length === 0) {
          <div class="erp-empty"><p>{{ 'POS.EMPTY_REFUNDS' | translate }}</p></div>
        } @else {
          <div class="mise-table-wrap">
            <table class="erp-table" data-testid="refunds-table">
              <thead>
                <tr>
                  <th>{{ 'INV.COL_DOC' | translate }}</th>
                  <th>{{ 'POS.REFUND_TITLE' | translate }}</th>
                  <th>{{ 'POS.CASHIER' | translate }}</th>
                  <th>{{ 'COMMON.STATUS' | translate }}</th>
                  <th class="num">{{ 'COMMON.TOTAL' | translate }}</th>
                  <th>{{ 'COMMON.ACTIONS' | translate }}</th>
                </tr>
              </thead>
              <tbody>
                @for (rf of refunds(); track rf.id) {
                  <tr>
                    <td class="mono"><strong>{{ rf.number }}</strong><div class="sub">{{ rf.original_sale_number }}</div></td>
                    <td>{{ rf.reason }}</td>
                    <td class="text-muted">
                      {{ rf.requested_by_name }}
                      @if (rf.approved_by_name) { → {{ rf.approved_by_name }} }
                    </td>
                    <td>
                      <span class="mise-badge"
                        [class.mise-badge-teal]="rf.status === 'completed'"
                        [class.mise-badge-warm]="rf.status === 'pending_approval'"
                        [class.mise-badge-danger]="rf.status === 'rejected'">
                        {{ 'STATUS.' + rf.status | translate }}
                      </span>
                    </td>
                    <td class="num"><strong>−{{ money(rf.total_amount) }}</strong></td>
                    <td>
                      @if (rf.status === 'pending_approval' && canApprove()) {
                        <div class="act-row">
                          <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" (click)="approve(rf)" [attr.data-testid]="'approve-refund-' + rf.number">
                            {{ 'POS.APPROVE_BTN' | translate }}
                          </button>
                          <button type="button" class="mise-btn mise-btn-ghost erp-btn-sm" (click)="reject(rf)">
                            {{ 'POS.REJECT_BTN' | translate }}
                          </button>
                        </div>
                      }
                    </td>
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
    .sim-pill { font-size: 11.5px; font-weight: 600; padding: 4px 10px; border-radius: 999px; background: #fef3c7; color: #92400e; border: 1px solid #fcd34d; }
    .split-layout { display: grid; grid-template-columns: minmax(0, 1fr); gap: 14px; }
    @media (min-width: 1100px) { .split-layout { grid-template-columns: minmax(0, 1.3fr) minmax(320px, 0.9fr); align-items: start; } }
    .detail-card { padding: 14px; display: flex; flex-direction: column; gap: 12px; }
    .panel-head { display: flex; justify-content: space-between; align-items: center; gap: 8px; padding: 12px 14px 0; }
    .detail-card .panel-head { padding: 0; }
    .panel-head h2 { margin: 0; font-size: 15px; }
    .detail-meta { display: flex; gap: 12px; flex-wrap: wrap; font-size: 12.5px; padding: 8px 10px; background: var(--bg-canvas); border-radius: 6px; }
    .refund-lines { display: flex; flex-direction: column; gap: 8px; }
    .rf-line { display: flex; justify-content: space-between; align-items: center; gap: 10px; padding: 8px 10px; border: 1px solid var(--border-subtle); border-radius: 6px; }
    .rf-qty-input { width: 84px; text-align: right; }
    .rf-form { display: flex; flex-direction: column; gap: 8px; border-top: 1px solid var(--border-subtle); padding-top: 10px; }
    .act-row { display: flex; gap: 6px; }
    .sub { font-size: 11.5px; color: var(--text-muted); }
  `,
})
export class PosReceiptsComponent {
  private readonly posApi = inject(PosApiService);
  private readonly tr = inject(TranslateService);
  readonly tenant = inject(TenantService);
  readonly i18n = inject(I18nService);

  readonly sales = signal<PosSale[]>([]);
  readonly refunds = signal<PosRefund[]>([]);
  readonly selected = signal<PosSale | null>(null);
  readonly busy = signal(false);
  readonly errorMsg = signal('');
  readonly toastMsg = signal('');

  search = '';
  refundMethod: 'cash' | 'card' = 'cash';
  refundReason = '';
  refundQtys: Record<string, string> = {};

  constructor() {
    effect(() => {
      const b = this.tenant.activeBranch();
      if (!b) return;
      this.reload();
    });
  }

  canApprove(): boolean {
    return this.tenant.hasPermission('pos.refund.approve');
  }

  reload(): void {
    const branchId = this.tenant.activeBranch()?.id;
    if (!branchId) return;
    this.posApi.getSales({ branch_id: branchId, search: this.search.trim(), page_size: 40 }).subscribe({
      next: (r) => this.sales.set(r.results),
      error: (err) => this.errorMsg.set(this.msg(err)),
    });
    if (this.tenant.hasPermission('pos.refund')) {
      this.posApi.getRefunds({ branch_id: branchId, page_size: 40 }).subscribe({
        next: (r) => this.refunds.set(r.results),
        error: (err) => this.errorMsg.set(this.msg(err)),
      });
    }
  }

  selectSale(s: PosSale): void {
    this.selected.set(s);
    this.refundQtys = {};
    this.refundReason = '';
    this.refundMethod = 'cash';
    this.errorMsg.set('');
  }

  canRefundAny(s: PosSale): boolean {
    return s.lines.some((l) => Number(l.refundable_qty) > 0);
  }

  submitRefund(sale: PosSale): void {
    const lines = sale.lines
      .map((l) => ({ sale_line_id: l.id, qty: (this.refundQtys[l.id] || '').trim().replace(',', '.') }))
      .filter((l) => l.qty !== '' && Number(l.qty) > 0);
    if (lines.length === 0) {
      this.errorMsg.set(this.tr.instant('COMMON.REQUIRED_FIELD'));
      return;
    }
    if (!this.refundReason.trim()) {
      this.errorMsg.set(this.tr.instant('POS.REFUND_REASON'));
      return;
    }
    this.busy.set(true);
    this.errorMsg.set('');
    this.posApi.createRefund(sale.id, {
      refund_method: this.refundMethod,
      reason: this.refundReason.trim(),
      lines,
      idempotency_key: genKey('ref'),
    }).subscribe({
      next: (rf) => {
        this.busy.set(false);
        this.toastMsg.set(`${rf.number} · ${this.tr.instant('STATUS.' + rf.status)}`);
        this.selected.set(null);
        this.reload();
      },
      error: (err) => {
        this.errorMsg.set(this.msg(err));
        this.busy.set(false);
      },
    });
  }

  approve(rf: PosRefund): void {
    this.busy.set(true);
    this.posApi.approveRefund(rf.id, genKey('app')).subscribe({
      next: (res) => {
        this.busy.set(false);
        this.toastMsg.set(`${res.number} · ${this.tr.instant('STATUS.' + res.status)}`);
        this.reload();
      },
      error: (err) => {
        this.errorMsg.set(this.msg(err));
        this.busy.set(false);
      },
    });
  }

  reject(rf: PosRefund): void {
    this.busy.set(true);
    this.posApi.rejectRefund(rf.id, 'Rejected by approver').subscribe({
      next: () => {
        this.busy.set(false);
        this.reload();
      },
      error: (err) => {
        this.errorMsg.set(this.msg(err));
        this.busy.set(false);
      },
    });
  }

  num(v: string): number {
    return Number(v || 0);
  }

  money(v: string | null | undefined): string {
    return formatMoney(v, this.i18n.currentLang());
  }

  qty(v: string | null | undefined): string {
    return formatQty(v, this.i18n.currentLang());
  }

  dt(v: string | null | undefined): string {
    return formatDateTime(v, this.i18n.currentLang());
  }

  private msg(err: unknown): string {
    return parseApiError(err, this.tr.instant('COMMON.ERROR_GENERIC'), this.tr.instant('COMMON.NETWORK_ERROR')).message;
  }
}
