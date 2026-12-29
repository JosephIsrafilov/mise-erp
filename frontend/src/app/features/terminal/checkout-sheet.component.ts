import { Component, EventEmitter, Output, computed, effect, input, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { TranslatePipe } from '@ngx-translate/core';

import { RestaurantOrder } from '../../core/restaurant.models';
import { formatCents, parseCents, splitEqualCents } from '../../core/terminal.logic';

export interface CheckoutSubmitEvent {
  mode: 'full' | 'by_guest';
  guest_no?: number;
  payments: { method: 'cash' | 'card'; amount: string; tendered_amount?: string }[];
}

@Component({
  selector: 'mise-checkout-sheet',
  standalone: true,
  imports: [FormsModule, TranslatePipe],
  template: `
    <div class="co-bg" (click)="cancelled.emit()"></div>
    <div class="co-panel" role="dialog" data-testid="checkout-sheet">
      <div class="co-head">
        <div>
          @if (order(); as ord) {
            <div class="co-title">{{ 'TERM.PAY_TITLE' | translate }} · #{{ ord.queue_number }}</div>
            <div class="co-sub">{{ ord.table_name || ('TERM.' + ord.order_type.toUpperCase() | translate) }}</div>
          } @else {
            <div class="co-title">{{ 'TERM.PAY_TITLE' | translate }}</div>
            <div class="co-sub">{{ titleLabel() }}</div>
          }
        </div>
        <button type="button" class="co-close" (click)="cancelled.emit()">✕</button>
      </div>

      <div class="co-body">
        @if (guests().length > 1) {
          <div class="split-row">
            <button type="button" [class.active]="mode() === 'full'" (click)="setMode('full')">
              {{ 'TERM.SPLIT_FULL' | translate }}
            </button>
            @for (g of guests(); track g) {
              <button type="button" [class.active]="mode() === 'by_guest' && selectedGuest() === g" (click)="setGuest(g)" [attr.data-testid]="'split-guest-' + g">
                {{ 'TERM.GUEST' | translate }} {{ g }}
              </button>
            }
          </div>
        }

        <div class="due-box">
          <span>{{ 'TERM.AMOUNT_DUE' | translate }}</span>
          <strong class="due-val" data-testid="checkout-amount-due">{{ dueAmount() }} ₼</strong>
        </div>

        <div class="method-tabs">
          <button type="button" [class.active]="method() === 'cash'" (click)="setMethod('cash')" data-testid="co-cash-btn">
            💵 {{ 'POS.METHOD_CASH' | translate }}
          </button>
          <button type="button" [class.active]="method() === 'card'" (click)="setMethod('card')" data-testid="co-card-btn">
            💳 {{ 'POS.METHOD_CARD' | translate }}
          </button>
          <button type="button" [class.active]="method() === 'split'" (click)="setMethod('split')" data-testid="co-split-btn">
            ⇄ {{ 'TERM.SPLIT_PAY' | translate }}
          </button>
        </div>

        @if (method() === 'cash') {
          <div class="quick-bills">
            <button type="button" (click)="tendered = dueAmount()">{{ 'TERM.EXACT' | translate }}</button>
            @for (bill of ['5.00','10.00','20.00','50.00']; track bill) {
              <button type="button" (click)="tendered = bill">{{ bill.replace('.00', '') }} ₼</button>
            }
          </div>
          <label class="f-lbl">{{ 'POS.TENDERED_CASH' | translate }} (₼)</label>
          <input class="f-inp" type="text" inputmode="decimal" [(ngModel)]="tendered" data-testid="co-tendered-input" />
          @if (hasChange()) {
            <div class="change-box" data-testid="checkout-change-box">{{ 'POS.CHANGE_DUE' | translate }}: <strong>{{ formatCents(changeCents()) }} ₼</strong></div>
          }
        } @else if (method() === 'split') {
          <div class="split-inputs">
            <div>
              <label class="f-lbl">{{ 'POS.METHOD_CASH' | translate }} (₼)</label>
              <input class="f-inp" type="text" inputmode="decimal" [(ngModel)]="splitCash" (ngModelChange)="syncSplitCard()" data-testid="co-split-cash" />
            </div>
            <div>
              <label class="f-lbl">{{ 'POS.METHOD_CARD' | translate }} (₼)</label>
              <input class="f-inp" type="text" inputmode="decimal" [(ngModel)]="splitCard" data-testid="co-split-card" />
            </div>
          </div>
        }

        <div class="sim-note">{{ 'POS.SIMULATED_BADGE' | translate }}</div>
      </div>

      <button type="button" class="pay-confirm" [disabled]="busy() || !isPaymentValid()" (click)="submit()" data-testid="checkout-confirm-btn">
        {{ 'TERM.CONFIRM_PAY' | translate }} · {{ dueAmount() }} ₼
      </button>
    </div>
  `,
  styles: `
    .co-bg { position: fixed; inset: 0; background: rgba(2, 6, 23, 0.78); z-index: 95; }
    .co-panel {
      position: fixed; left: 50%; top: 50%; transform: translate(-50%, -50%);
      width: min(460px, calc(100vw - 20px)); max-height: 92dvh;
      background: #0f172a; color: #f8fafc; border: 1px solid #334155;
      border-radius: 20px; padding: 18px; z-index: 96;
      display: flex; flex-direction: column; gap: 14px; overflow-y: auto;
    }
    .co-head { display: flex; justify-content: space-between; align-items: center; }
    .co-title { font-size: 18px; font-weight: 700; }
    .co-sub { font-size: 12.5px; color: #94a3b8; }
    .co-close { width: 38px; height: 38px; border-radius: 10px; border: 1px solid #334155; background: #1e293b; color: #e2e8f0; cursor: pointer; }
    .co-body { display: flex; flex-direction: column; gap: 12px; }
    .split-row, .method-tabs { display: flex; gap: 8px; flex-wrap: wrap; }
    .split-row button, .method-tabs button {
      flex: 1; min-height: 44px; padding: 0 10px; border-radius: 10px;
      border: 1px solid #334155; background: #1e293b; color: #cbd5e1;
      font-size: 13px; font-weight: 600; cursor: pointer;
    }
    .split-row button.active, .method-tabs button.active { background: #0e7c66; border-color: #10b981; color: #fff; }
    .due-box { display: flex; justify-content: space-between; align-items: baseline; padding: 14px; border-radius: 12px; background: #1e293b; }
    .due-val { font-size: 26px; font-family: 'IBM Plex Mono', monospace; color: #34d399; }
    .quick-bills { display: grid; grid-template-columns: repeat(5, 1fr); gap: 6px; }
    .quick-bills button { min-height: 42px; border-radius: 10px; border: 1px solid #334155; background: #172033; color: #f8fafc; font-weight: 700; font-size: 12.5px; cursor: pointer; }
    .f-lbl { display: block; font-size: 12px; color: #94a3b8; font-weight: 600; }
    .f-inp { width: 100%; min-height: 46px; border-radius: 10px; border: 1px solid #475569; background: #0b1120; color: #f8fafc; font-size: 18px; font-family: 'IBM Plex Mono', monospace; padding: 0 12px; box-sizing: border-box; }
    .split-inputs { display: grid; grid-template-columns: 1fr 1fr; gap: 10px; }
    .change-box { padding: 10px 12px; border-radius: 10px; background: #064e3b; color: #a7f3d0; font-size: 15px; }
    .sim-note { font-size: 11.5px; color: #fcd34d; text-align: center; }
    .pay-confirm { width: 100%; min-height: 54px; border-radius: 14px; border: none; background: #10b981; color: #052e16; font-size: 17px; font-weight: 800; cursor: pointer; }
    .pay-confirm:disabled { opacity: 0.5; cursor: not-allowed; }
  `,
})
export class CheckoutSheetComponent {
  readonly order = input<RestaurantOrder | null>(null);
  readonly retailTotal = input<string | null>(null);
  readonly titleLabel = input<string>('');
  readonly busy = input<boolean>(false);
  @Output() submitted = new EventEmitter<CheckoutSubmitEvent>();
  @Output() cancelled = new EventEmitter<void>();

  readonly mode = signal<'full' | 'by_guest'>('full');
  readonly selectedGuest = signal<number>(1);
  readonly method = signal<'cash' | 'card' | 'split'>('cash');
  tendered = '0.00';
  splitCash = '0.00';
  splitCard = '0.00';
  readonly formatCents = formatCents;

  readonly guests = computed(() => {
    const set = new Set<number>();
    for (const l of this.order()?.lines ?? []) {
      if (l.kds_status !== 'voided' && parseCents(l.unpaid_amount) > 0n) {
        set.add(l.guest_no);
      }
    }
    return Array.from(set).sort((a, b) => a - b);
  });

  readonly dueAmount = computed(() => {
    const rt = this.retailTotal();
    if (rt !== null) return rt;
    if (this.mode() === 'full') return this.order()?.unpaid_amount ?? '0.00';
    let sum = 0n;
    for (const l of this.order()?.lines ?? []) {
      if (l.kds_status !== 'voided' && l.guest_no === this.selectedGuest()) {
        sum += parseCents(l.unpaid_amount);
      }
    }
    return formatCents(sum);
  });

  constructor() {
    effect(() => {
      // Reset amounts whenever the order or retail total changes
      void this.order();
      void this.retailTotal();
      this.mode.set('full');
      this.method.set('cash');
      this.resetAmounts();
    });
  }

  setMode(m: 'full'): void {
    this.mode.set(m);
    this.resetAmounts();
  }

  setGuest(g: number): void {
    this.mode.set('by_guest');
    this.selectedGuest.set(g);
    this.resetAmounts();
  }

  setMethod(m: 'cash' | 'card' | 'split'): void {
    this.method.set(m);
    this.resetAmounts();
  }

  private resetAmounts(): void {
    const due = this.dueAmount();
    this.tendered = due;
    const [a, b] = splitEqualCents(due, 2);
    this.splitCash = a;
    this.splitCard = b;
  }

  syncSplitCard(): void {
    const due = parseCents(this.dueAmount());
    const cash = parseCents(this.splitCash);
    this.splitCard = formatCents(due > cash ? due - cash : 0n);
  }

  changeCents(): bigint {
    const diff = parseCents(this.tendered) - parseCents(this.dueAmount());
    return diff > 0n ? diff : 0n;
  }

  hasChange(): boolean {
    return this.changeCents() > 0n;
  }

  isPaymentValid(): boolean {
    const due = parseCents(this.dueAmount());
    if (due <= 0n) return false;
    if (this.method() === 'split') {
      return parseCents(this.splitCash) + parseCents(this.splitCard) === due;
    }
    return true;
  }

  submit(): void {
    if (!this.isPaymentValid()) return;
    const due = this.dueAmount();
    const payments =
      this.method() === 'cash'
        ? [{ method: 'cash' as const, amount: due, tendered_amount: parseCents(this.tendered) >= parseCents(due) ? this.tendered.replace(',', '.') : due }]
        : this.method() === 'card'
          ? [{ method: 'card' as const, amount: due }]
          : [
              ...(parseCents(this.splitCash) > 0n ? [{ method: 'cash' as const, amount: formatCents(parseCents(this.splitCash)), tendered_amount: formatCents(parseCents(this.splitCash)) }] : []),
              ...(parseCents(this.splitCard) > 0n ? [{ method: 'card' as const, amount: formatCents(parseCents(this.splitCard)) }] : []),
            ];
    this.submitted.emit({
      mode: this.mode(),
      guest_no: this.mode() === 'by_guest' ? this.selectedGuest() : undefined,
      payments,
    });
  }
}
