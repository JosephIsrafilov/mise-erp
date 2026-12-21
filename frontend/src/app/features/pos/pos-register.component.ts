import { Component, ElementRef, OnDestroy, ViewChild, computed, effect, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { RouterLink } from '@angular/router';
import {
  LucideBanknote,
  LucideCheckCircle2,
  LucideCreditCard,
  LucideMinus,
  LucidePlus,
  LucideReceipt,
  LucideRefreshCw,
  LucideSearch,
  LucideShoppingBag,
  LucideTrash2,
  LucideTriangleAlert,
  LucideX,
} from '@lucide/angular';
import { TranslatePipe, TranslateService } from '@ngx-translate/core';
import { Subscription } from 'rxjs';

import { AuthService } from '../../core/auth.service';
import { formatDateTime, formatMoney, formatQty, parseApiError } from '../../core/format';
import { I18nService } from '../../core/i18n.service';
import { PosApiService } from '../../core/pos-api.service';
import { PosCatalogItem, PosRegister, PosSale, PosShift } from '../../core/pos.models';
import { TenantService } from '../../core/tenant.service';

interface CartLine {
  item: PosCatalogItem;
  qty: number;
}

function genKey(prefix: string): string {
  const rand = typeof crypto !== 'undefined' && crypto.randomUUID
    ? crypto.randomUUID()
    : `${Date.now()}-${Math.random().toString(16).slice(2)}`;
  return `${prefix}-${rand}`;
}

function centsOf(raw: string): bigint {
  const cleaned = raw.trim().replace(',', '.');
  if (!/^-?\d+(\.\d+)?$/.test(cleaned)) return 0n;
  const neg = cleaned.startsWith('-');
  const [i, f = ''] = (neg ? cleaned.slice(1) : cleaned).split('.');
  const val = BigInt(i) * 100n + BigInt((f + '00').slice(0, 2));
  return neg ? -val : val;
}

function centsToStr(c: bigint): string {
  const neg = c < 0n;
  const abs = neg ? -c : c;
  return `${neg ? '-' : ''}${abs / 100n}.${String(abs % 100n).padStart(2, '0')}`;
}

@Component({
  selector: 'mise-pos-register',
  standalone: true,
  imports: [
    FormsModule,
    RouterLink,
    TranslatePipe,
    LucideSearch,
    LucidePlus,
    LucideMinus,
    LucideTrash2,
    LucideShoppingBag,
    LucideBanknote,
    LucideCreditCard,
    LucideCheckCircle2,
    LucideReceipt,
    LucideTriangleAlert,
    LucideRefreshCw,
    LucideX,
  ],
  template: `
    <div class="erp-page pos-page fade-in">
      <!-- Top POS bar -->
      <div class="pos-head">
        <div class="pos-head-left">
          <h1 data-testid="pos-title">{{ 'POS.TITLE' | translate }}</h1>
          <span class="sim-badge" data-testid="pos-simulated-badge">{{ 'POS.SIMULATED_BADGE' | translate }}</span>
        </div>

        <div class="pos-head-right">
          @if (registers().length > 1) {
            <select
              class="erp-select-sm"
              [ngModel]="selectedRegisterId()"
              (ngModelChange)="onRegisterChange($event)"
              [attr.aria-label]="'POS.SELECT_REGISTER' | translate"
              data-testid="pos-register-select"
            >
              @for (r of registers(); track r.id) {
                <option [value]="r.id">{{ r.name }} ({{ r.branch_name }})</option>
              }
            </select>
          } @else if (activeRegister(); as reg) {
            <span class="reg-pill">{{ reg.name }}</span>
          }

          <span class="staff-pill" data-testid="pos-staff-name">{{ auth.currentUser()?.full_name }}</span>

          <a routerLink="/pos/receipts" class="mise-btn mise-btn-secondary erp-btn-sm" data-testid="pos-go-receipts">
            <svg lucideReceipt [size]="15"></svg>
            {{ 'NAV.POS_RECEIPTS' | translate }}
          </a>

          @if (activeShift(); as sh) {
            <button
              type="button"
              class="mise-btn mise-btn-secondary erp-btn-sm"
              (click)="openCloseShiftModal()"
              data-testid="pos-close-shift-btn"
            >
              {{ 'POS.CLOSE_SHIFT_BTN' | translate }}
            </button>
          }
        </div>
      </div>

      @if (errorMsg()) {
        <div class="mise-alert mise-alert-danger" role="alert" data-testid="pos-error">
          <div class="mise-alert-body">
            <svg lucideTriangleAlert [size]="16" style="flex-shrink:0;margin-top:1px"></svg>
            <span>{{ errorMsg() }}</span>
          </div>
          <button type="button" class="mise-btn mise-btn-ghost erp-btn-sm" (click)="errorMsg.set('')">
            <svg lucideX [size]="14"></svg>
          </button>
        </div>
      }

      @if (uncertainKey()) {
        <div class="mise-alert mise-alert-warning" role="alert" data-testid="pos-uncertain-alert">
          <div class="mise-alert-body">
            <svg lucideTriangleAlert [size]="16" style="flex-shrink:0;margin-top:1px"></svg>
            <div>
              <strong>{{ 'POS.UNCERTAIN_TITLE' | translate }}</strong>
              <div>{{ 'POS.UNCERTAIN_BODY' | translate }}</div>
            </div>
          </div>
          <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" (click)="checkUncertainSale()" data-testid="pos-check-status-btn">
            <svg lucideRefreshCw [size]="14"></svg>
            {{ 'POS.CHECK_STATUS_BTN' | translate }}
          </button>
        </div>
      }

      @if (loading()) {
        <div class="erp-panel" style="padding: 28px; text-align: center;">{{ 'COMMON.LOADING' | translate }}</div>
      } @else if (registers().length === 0) {
        <div class="erp-panel erp-empty" data-testid="pos-no-registers">
          <p>{{ 'POS.NO_REGISTERS' | translate }}</p>
        </div>
      } @else if (!activeShift()) {
        <!-- Open Shift Gate -->
        <section class="erp-panel open-shift-card" data-testid="pos-open-shift-panel">
          <h2>{{ 'POS.OPEN_SHIFT_TITLE' | translate }}</h2>
          <p class="text-muted">{{ 'POS.OPEN_SHIFT_SUB' | translate }}</p>
          <div class="open-shift-meta">
            <div><span class="text-muted">{{ 'SCOPE.BRANCH' | translate }}:</span> <strong>{{ activeRegister()?.branch_name }}</strong></div>
            <div><span class="text-muted">{{ 'POS.SELECT_REGISTER' | translate }}:</span> <strong>{{ activeRegister()?.name }}</strong></div>
            <div><span class="text-muted">{{ 'POS.CASHIER' | translate }}:</span> <strong>{{ auth.currentUser()?.full_name }}</strong></div>
          </div>
          <form (ngSubmit)="submitOpenShift()" class="open-shift-form">
            <label class="mise-label" for="pos-opening-float">{{ 'POS.OPENING_FLOAT' | translate }} (₼)</label>
            <input
              id="pos-opening-float"
              class="mise-input tabular"
              type="text"
              inputmode="decimal"
              [(ngModel)]="openingFloat"
              name="openingFloat"
              data-testid="pos-opening-float-input"
            />
            <button
              type="submit"
              class="mise-btn mise-btn-primary pos-big-btn"
              [disabled]="busy()"
              data-testid="pos-open-shift-submit"
            >
              {{ 'POS.OPEN_SHIFT_BTN' | translate }}
            </button>
          </form>
        </section>
      } @else if (activeShift(); as sh) {
        <!-- Shift status strip -->
        <div class="shift-strip" data-testid="pos-active-shift-strip">
          <span class="mise-badge mise-badge-teal">{{ 'POS.SHIFT_NUMBER' | translate }}: {{ sh.number }}</span>
          <span class="tabular">{{ 'POS.EXPECTED_CASH' | translate }}: <strong data-testid="pos-expected-cash">{{ money(sh.expected_cash) }}</strong></span>
          <span class="tabular">{{ 'POS.CARD_TOTAL' | translate }}: <strong>{{ money(sh.card_net) }}</strong></span>
          <span class="tabular">{{ 'DASHBOARD.SALES_NET' | translate }}: <strong data-testid="pos-shift-net-sales">{{ money(sh.net_sales) }}</strong></span>
        </div>

        <!-- Side-by-side POS Grid -->
        <div class="pos-grid">
          <!-- Catalog Column -->
          <section class="erp-panel pos-catalog-pane">
            <div class="pos-search-bar">
              <div class="erp-search pos-search-box">
                <svg lucideSearch [size]="16"></svg>
                <input
                  #searchInput
                  class="mise-input"
                  [placeholder]="'POS.SEARCH_PLACEHOLDER' | translate"
                  [(ngModel)]="searchQuery"
                  (ngModelChange)="onSearchChange()"
                  (keydown.enter)="onScanEnter($event)"
                  data-testid="pos-search-input"
                  autocomplete="off"
                />
              </div>
            </div>

            <div class="catalog-grid" data-testid="pos-catalog-grid">
              @for (item of catalog(); track item.variant_id) {
                <button
                  type="button"
                  class="pos-tile"
                  [disabled]="item.track_inventory && isOutOfStock(item)"
                  (click)="addToCart(item)"
                  [attr.data-testid]="'pos-item-' + item.sku"
                >
                  <div class="tile-top">
                    <span class="tile-name">{{ item.variant_name || item.product_name }}</span>
                    @if (!item.track_inventory) {
                      <span class="mise-badge mise-badge-info">{{ 'POS.SERVICE_TAG' | translate }}</span>
                    } @else if (isOutOfStock(item)) {
                      <span class="mise-badge mise-badge-danger">{{ 'POS.OUT_OF_STOCK' | translate }}</span>
                    }
                  </div>
                  <div class="tile-sku mono">{{ item.sku }}</div>
                  <div class="tile-bottom">
                    <strong class="tile-price tabular">{{ money(item.retail_price) }}</strong>
                    @if (item.track_inventory) {
                      <span class="tile-stock tabular">
                        {{ 'POS.AVAILABLE_SHORT' | translate }}: {{ qty(item.available_qty) }}
                      </span>
                    }
                  </div>
                </button>
              }
            </div>
          </section>

          <!-- Cart / Checkout / Receipt Column -->
          <aside class="erp-panel pos-cart-pane" [class.mobile-sheet-open]="mobileCartOpen()" data-testid="pos-cart-pane">
            <div class="cart-head">
              <h2>
                <svg lucideShoppingBag [size]="16"></svg>
                @if (completedSale()) {
                  {{ 'POS.RECEIPT_READY' | translate }}
                } @else if (checkoutSale()) {
                  {{ 'POS.CHECKOUT_TITLE' | translate }}
                } @else {
                  {{ 'POS.CART_TITLE' | translate }}
                }
              </h2>
              <button
                type="button"
                class="mise-btn mise-btn-ghost erp-btn-sm mobile-close-cart"
                (click)="mobileCartOpen.set(false)"
              >
                <svg lucideX [size]="16"></svg>
              </button>
              @if (!checkoutSale() && !completedSale() && cart().length > 0) {
                <button type="button" class="mise-btn mise-btn-ghost erp-btn-sm" (click)="clearCart()">
                  {{ 'POS.CLEAR_CART' | translate }}
                </button>
              }
            </div>

            <!-- 1. Completed Receipt View -->
            @if (completedSale(); as rec) {
              <div class="receipt-view" data-testid="pos-receipt-view">
                <div class="receipt-ok">
                  <svg lucideCheckCircle2 [size]="28"></svg>
                  <div>
                    <div class="mono receipt-num" data-testid="pos-receipt-number">{{ rec.number }}</div>
                    <div class="text-muted small">{{ 'POS.SIMULATED_BADGE' | translate }}</div>
                  </div>
                </div>
                <div class="receipt-lines">
                  @for (ln of rec.lines; track ln.id) {
                    <div class="receipt-line">
                      <span>{{ ln.variant_name || ln.product_name }} × {{ qty(ln.qty) }}</span>
                      <span class="tabular">{{ money(ln.line_total) }}</span>
                    </div>
                  }
                </div>
                <div class="receipt-totals">
                  <div class="r-row"><span>{{ 'COMMON.TOTAL' | translate }}</span><strong class="tabular">{{ money(rec.total_amount) }}</strong></div>
                  <div class="r-row"><span>{{ 'POS.PAID_CASH' | translate }}</span><span class="tabular">{{ money(rec.paid_cash) }}</span></div>
                  <div class="r-row"><span>{{ 'POS.PAID_CARD' | translate }}</span><span class="tabular">{{ money(rec.paid_card) }}</span></div>
                  @if (hasPositive(rec.cash_change)) {
                    <div class="r-row"><span>{{ 'POS.CHANGE_DUE' | translate }}</span><strong class="tabular">{{ money(rec.cash_change) }}</strong></div>
                  }
                </div>
                <button type="button" class="mise-btn mise-btn-primary pos-big-btn" (click)="startNewSale()" data-testid="pos-new-sale-btn">
                  {{ 'POS.NEW_SALE' | translate }}
                </button>
              </div>
            } @else if (checkoutSale(); as cs) {
              <!-- 2. Split Simulated Payment View -->
              <div class="checkout-view" data-testid="pos-checkout-view">
                <div class="checkout-summary">
                  <div class="r-row"><span class="mono">{{ cs.number }}</span><span class="mise-badge mise-badge-warm">{{ 'STATUS.' + cs.status | translate }}</span></div>
                  <div class="r-row"><span>{{ 'COMMON.TOTAL' | translate }}</span><strong class="tabular">{{ money(cs.total_amount) }}</strong></div>
                  <div class="r-row"><span>{{ 'POS.PAID_CASH' | translate }}</span><span class="tabular">{{ money(cs.paid_cash) }}</span></div>
                  <div class="r-row"><span>{{ 'POS.PAID_CARD' | translate }}</span><span class="tabular">{{ money(cs.paid_card) }}</span></div>
                  <div class="r-row due-row"><span>{{ 'POS.REMAINING_DUE' | translate }}</span><strong class="tabular" data-testid="pos-balance-due">{{ money(cs.balance_due) }}</strong></div>
                </div>

                <div class="method-toggle">
                  <button
                    type="button"
                    class="mise-btn method-btn"
                    [class.mise-btn-primary]="payMethod() === 'cash'"
                    [class.mise-btn-secondary]="payMethod() !== 'cash'"
                    (click)="setPayMethod('cash')"
                    data-testid="pos-method-cash"
                  >
                    <svg lucideBanknote [size]="16"></svg>
                    {{ 'POS.METHOD_CASH' | translate }}
                  </button>
                  <button
                    type="button"
                    class="mise-btn method-btn"
                    [class.mise-btn-primary]="payMethod() === 'card'"
                    [class.mise-btn-secondary]="payMethod() !== 'card'"
                    (click)="setPayMethod('card')"
                    data-testid="pos-method-card"
                  >
                    <svg lucideCreditCard [size]="16"></svg>
                    {{ 'POS.METHOD_CARD' | translate }}
                  </button>
                </div>

                <div class="pay-field">
                  <label class="mise-label" for="pos-pay-amt">{{ 'POS.AMOUNT_TO_APPLY' | translate }} (₼)</label>
                  <input
                    id="pos-pay-amt"
                    class="mise-input tabular"
                    type="text"
                    inputmode="decimal"
                    [(ngModel)]="payAmount"
                    data-testid="pos-pay-amount-input"
                  />
                </div>

                @if (payMethod() === 'cash') {
                  <div class="pay-field">
                    <label class="mise-label" for="pos-pay-tend">{{ 'POS.TENDERED_CASH' | translate }} (₼)</label>
                    <input
                      id="pos-pay-tend"
                      class="mise-input tabular"
                      type="text"
                      inputmode="decimal"
                      [(ngModel)]="cashTendered"
                      data-testid="pos-cash-tendered-input"
                    />
                    @if (hasPreviewChange()) {
                      <div class="change-preview tabular" data-testid="pos-change-preview">
                        {{ 'POS.CHANGE_DUE' | translate }}: <strong>{{ money(centsStr(previewChange())) }}</strong>
                      </div>
                    }
                  </div>
                }

                <button
                  type="button"
                  class="mise-btn mise-btn-primary pos-big-btn"
                  [disabled]="busy()"
                  (click)="submitPayment()"
                  data-testid="pos-accept-payment-btn"
                >
                  {{ 'POS.ACCEPT_PAYMENT' | translate: {
                    method: (('POS.METHOD_' + payMethod().toUpperCase()) | translate),
                    amount: money(payAmount)
                  } }}
                </button>

                <button
                  type="button"
                  class="mise-btn mise-btn-ghost erp-btn-sm cancel-link"
                  [disabled]="busy()"
                  (click)="cancelCheckoutSale()"
                  data-testid="pos-cancel-sale-btn"
                >
                  {{ 'POS.CANCEL_SALE' | translate }}
                </button>
              </div>
            } @else {
              <!-- 3. Cart Building View -->
              <div class="cart-lines" data-testid="pos-cart-lines">
                @if (cart().length === 0) {
                  <div class="cart-empty">{{ 'POS.CART_EMPTY' | translate }}</div>
                } @else {
                  @for (ln of cart(); track ln.item.variant_id) {
                    <div class="cart-line" [attr.data-testid]="'pos-cart-line-' + ln.item.sku">
                      <div class="cl-info">
                        <div class="cl-name">{{ ln.item.variant_name || ln.item.product_name }}</div>
                        <div class="cl-sub mono">{{ ln.item.sku }} · {{ money(ln.item.retail_price) }}</div>
                      </div>
                      <div class="cl-qty">
                        <button type="button" class="qty-btn" (click)="stepQty(ln.item.variant_id, -1)" [attr.aria-label]="'−'">
                          <svg lucideMinus [size]="14"></svg>
                        </button>
                        <span class="tabular qty-val">{{ ln.qty }}</span>
                        <button type="button" class="qty-btn" (click)="stepQty(ln.item.variant_id, 1)" [attr.aria-label]="'+'">
                          <svg lucidePlus [size]="14"></svg>
                        </button>
                        <button type="button" class="qty-btn danger" (click)="removeLine(ln.item.variant_id)">
                          <svg lucideTrash2 [size]="14"></svg>
                        </button>
                      </div>
                    </div>
                  }
                }
              </div>

              <div class="cart-foot">
                <div class="cart-total-row">
                  <span>{{ 'COMMON.TOTAL' | translate }}</span>
                  <strong class="tabular cart-total-val" data-testid="pos-cart-total">{{ money(cartTotalStr()) }}</strong>
                </div>
                <button
                  type="button"
                  class="mise-btn mise-btn-primary pos-big-btn"
                  [disabled]="cart().length === 0 || busy()"
                  (click)="proceedToCheckout()"
                  data-testid="pos-pay-cta"
                >
                  {{ 'POS.PAY_CTA' | translate: { amount: money(cartTotalStr()) } }}
                </button>
              </div>
            }
          </aside>
        </div>

        <!-- Mobile pinned bottom cart bar (< 768px) -->
        @if (!mobileCartOpen() && !completedSale()) {
          <button
            type="button"
            class="mobile-cart-bar"
            (click)="mobileCartOpen.set(true)"
            data-testid="pos-mobile-cart-bar"
          >
            <span>{{ 'POS.OPEN_CART_MOBILE' | translate: { count: cartCount() } }}</span>
            <strong class="tabular">{{ money(checkoutSale() ? checkoutSale()!.balance_due : cartTotalStr()) }}</strong>
          </button>
        }

        <!-- Close shift modal -->
        @if (closeShiftOpen()) {
          <div class="modal-backdrop" (click)="closeShiftOpen.set(false)"></div>
          <div class="modal-card" role="dialog" data-testid="pos-close-shift-dialog">
            <div class="cart-head">
              <h2>{{ 'POS.CLOSE_SHIFT_BTN' | translate }} · {{ sh.number }}</h2>
              <button type="button" class="mise-btn mise-btn-ghost erp-btn-sm" (click)="closeShiftOpen.set(false)">
                <svg lucideX [size]="16"></svg>
              </button>
            </div>
            @if ((sh.open_draft_sales_count ?? 0) > 0) {
              <div class="mise-alert mise-alert-warning" data-testid="pos-close-drafts-warn">
                {{ 'POS.CLOSE_OPEN_DRAFTS_WARN' | translate: { count: sh.open_draft_sales_count } }}
              </div>
            }
            @if (sh.unsettled_sales_count > 0) {
              <div class="mise-alert mise-alert-warning">
                {{ 'POS.CLOSE_UNSETTLED_WARN' | translate: { count: sh.unsettled_sales_count } }}
              </div>
            }
            <div class="checkout-summary">
              <div class="r-row"><span>{{ 'POS.OPENING_FLOAT' | translate }}</span><span class="tabular">{{ money(sh.opening_float) }}</span></div>
              <div class="r-row"><span>{{ 'POS.PAID_CASH' | translate }} (+ / −)</span><span class="tabular">{{ money(sh.cash_in) }} / −{{ money(sh.cash_out) }}</span></div>
              <div class="r-row"><span>{{ 'POS.CARD_TOTAL' | translate }}</span><span class="tabular">{{ money(sh.card_net) }}</span></div>
              <div class="r-row due-row"><span>{{ 'POS.EXPECTED_CASH' | translate }}</span><strong class="tabular" data-testid="pos-close-expected">{{ money(sh.expected_cash) }}</strong></div>
            </div>
            <div class="pay-field">
              <label class="mise-label" for="pos-counted-cash">{{ 'POS.COUNTED_CASH' | translate }} (₼)</label>
              <input
                id="pos-counted-cash"
                class="mise-input tabular"
                type="text"
                inputmode="decimal"
                [(ngModel)]="countedCash"
                data-testid="pos-counted-cash-input"
              />
            </div>
            @if (hasCloseDiscrepancy()) {
              <div class="pay-field">
                <label class="mise-label" for="pos-disc-note">{{ 'POS.DISCREPANCY_NOTE' | translate }} ({{ money(centsStr(closeDiscrepancyCents())) }})</label>
                <input
                  id="pos-disc-note"
                  class="mise-input"
                  type="text"
                  [(ngModel)]="discrepancyNote"
                  data-testid="pos-discrepancy-note-input"
                />
              </div>
            }
            <button
              type="button"
              class="mise-btn mise-btn-primary pos-big-btn"
              [disabled]="busy()"
              (click)="submitCloseShift()"
              data-testid="pos-confirm-close-shift"
            >
              {{ 'POS.CLOSE_CONFIRM' | translate }}
            </button>
          </div>
        }
      }
    </div>
  `,
  styles: `
    .pos-page { display: flex; flex-direction: column; gap: 12px; }
    .pos-head { display: flex; align-items: center; justify-content: space-between; gap: 12px; flex-wrap: wrap; }
    .pos-head-left, .pos-head-right { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; }
    .pos-head h1 { margin: 0; font-size: 20px; }
    .sim-badge { font-size: 11.5px; font-weight: 600; padding: 3px 8px; border-radius: 999px; background: #fef3c7; color: #92400e; border: 1px solid #fcd34d; }
    .reg-pill, .staff-pill { font-size: 12.5px; font-weight: 600; color: var(--text-secondary); background: var(--bg-surface); border: 1px solid var(--border-subtle); border-radius: 6px; padding: 4px 10px; }

    .open-shift-card { max-width: 460px; margin: 24px auto; padding: 24px; display: flex; flex-direction: column; gap: 14px; }
    .open-shift-card h2 { margin: 0; font-size: 18px; }
    .open-shift-meta { display: flex; flex-direction: column; gap: 6px; padding: 12px; background: var(--bg-canvas); border-radius: 8px; font-size: 13px; }
    .open-shift-form { display: flex; flex-direction: column; gap: 10px; }
    .pos-big-btn { width: 100%; min-height: 46px; font-size: 15px; font-weight: 700; justify-content: center; }

    .shift-strip { display: flex; align-items: center; gap: 16px; flex-wrap: wrap; padding: 8px 14px; background: var(--bg-surface); border: 1px solid var(--border-subtle); border-radius: 8px; font-size: 13px; }

    .pos-grid { display: grid; grid-template-columns: minmax(0, 1fr) 380px; gap: 14px; align-items: start; }
    .pos-catalog-pane { padding: 12px; display: flex; flex-direction: column; gap: 12px; }
    .pos-search-box { width: 100%; max-width: none; }
    .catalog-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(195px, 1fr)); gap: 10px; }

    .pos-tile {
      display: flex; flex-direction: column; gap: 6px; text-align: left;
      padding: 12px; min-height: 98px; border-radius: 8px;
      border: 1px solid var(--border-subtle); background: var(--bg-canvas);
      color: var(--text-primary); cursor: pointer; overflow: hidden;
      transition: border-color 0.12s, background 0.12s;
    }
    .pos-tile:hover:not(:disabled) { border-color: var(--accent-primary); background: var(--bg-surface); }
    .pos-tile:disabled { opacity: 0.55; cursor: not-allowed; }
    .tile-top { display: flex; flex-direction: column; align-items: flex-start; gap: 4px; width: 100%; }
    .tile-top .mise-badge { font-size: 10.5px; white-space: nowrap; flex-shrink: 0; }
    .tile-name { font-size: 13.5px; font-weight: 600; line-height: 1.25; overflow-wrap: anywhere; }
    .tile-sku { font-size: 11px; color: var(--text-muted); }
    .tile-bottom { margin-top: auto; display: flex; justify-content: space-between; align-items: baseline; gap: 6px; }
    .tile-price { font-size: 15px; color: var(--accent-primary); }
    .tile-stock { font-size: 11.5px; color: var(--text-secondary); }

    .pos-cart-pane { padding: 14px; display: flex; flex-direction: column; gap: 12px; position: sticky; top: 68px; }
    .cart-head { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
    .cart-head h2 { margin: 0; font-size: 15px; display: flex; align-items: center; gap: 8px; }
    .cart-lines { display: flex; flex-direction: column; gap: 8px; max-height: 48vh; overflow-y: auto; }
    .cart-empty { color: var(--text-muted); font-size: 13px; padding: 24px 8px; text-align: center; }
    .cart-line { display: flex; justify-content: space-between; align-items: center; gap: 8px; padding: 8px 10px; border-radius: 6px; background: var(--bg-canvas); border: 1px solid var(--border-subtle); }
    .cl-info { min-width: 0; }
    .cl-name { font-size: 13px; font-weight: 600; }
    .cl-sub { font-size: 11.5px; color: var(--text-muted); }
    .cl-qty { display: flex; align-items: center; gap: 4px; flex-shrink: 0; }
    .qty-btn { width: 32px; height: 32px; display: inline-flex; align-items: center; justify-content: center; border-radius: 6px; border: 1px solid var(--border-strong); background: var(--bg-surface); cursor: pointer; }
    .qty-btn.danger { color: #b91c1c; border-color: #fecaca; }
    .qty-val { min-width: 24px; text-align: center; font-weight: 600; font-size: 13px; }
    .cart-foot { border-top: 1px solid var(--border-subtle); padding-top: 12px; display: flex; flex-direction: column; gap: 10px; }
    .cart-total-row { display: flex; justify-content: space-between; align-items: baseline; font-size: 14px; }
    .cart-total-val { font-size: 20px; }

    .checkout-view, .receipt-view { display: flex; flex-direction: column; gap: 12px; }
    .checkout-summary, .receipt-totals { display: flex; flex-direction: column; gap: 6px; padding: 10px 12px; border-radius: 8px; background: var(--bg-canvas); border: 1px solid var(--border-subtle); font-size: 13px; }
    .r-row { display: flex; justify-content: space-between; align-items: center; gap: 8px; }
    .due-row { border-top: 1px solid var(--border-subtle); padding-top: 6px; margin-top: 2px; font-size: 15px; }
    .method-toggle { display: grid; grid-template-columns: 1fr 1fr; gap: 8px; }
    .method-btn { min-height: 44px; justify-content: center; }
    .pay-field { display: flex; flex-direction: column; gap: 4px; }
    .change-preview { font-size: 13px; color: #065f46; padding: 6px 8px; border-radius: 6px; background: #d1fae5; }
    .cancel-link { color: #b91c1c; justify-content: center; }
    .receipt-ok { display: flex; align-items: center; gap: 10px; color: #065f46; padding: 10px; border-radius: 8px; background: #ecfdf5; border: 1px solid #a7f3d0; }
    .receipt-num { font-size: 15px; font-weight: 700; color: var(--text-primary); }
    .receipt-lines { display: flex; flex-direction: column; gap: 6px; font-size: 13px; }
    .receipt-line { display: flex; justify-content: space-between; gap: 8px; }

    .mobile-close-cart, .mobile-cart-bar { display: none; }
    .modal-backdrop { position: fixed; inset: 0; background: rgba(15, 23, 42, 0.45); z-index: 60; }
    .modal-card { position: fixed; top: 50%; left: 50%; transform: translate(-50%, -50%); width: min(440px, calc(100vw - 24px)); background: var(--bg-surface); border-radius: 12px; padding: 20px; border: 1px solid var(--border-subtle); box-shadow: 0 20px 40px rgba(15, 23, 42, 0.25); z-index: 61; display: flex; flex-direction: column; gap: 12px; }

    @media (max-width: 1024px) {
      .pos-grid { grid-template-columns: minmax(0, 1fr) 320px; }
    }
    @media (max-width: 767px) {
      .pos-page { padding-bottom: 72px; }
      .pos-grid { grid-template-columns: 1fr; }
      .pos-cart-pane { display: none; position: fixed; left: 0; right: 0; bottom: 0; top: auto; max-height: 86vh; overflow-y: auto; z-index: 55; border-radius: 14px 14px 0 0; box-shadow: 0 -10px 30px rgba(15,23,42,0.22); }
      .pos-cart-pane.mobile-sheet-open { display: flex; }
      .mobile-close-cart { display: inline-flex; }
      .mobile-cart-bar {
        display: flex; position: fixed; left: 12px; right: 12px; bottom: 12px; z-index: 50;
        min-height: 50px; padding: 0 18px; border-radius: 10px; border: none;
        background: var(--accent-primary); color: #ffffff;
        align-items: center; justify-content: space-between; font-size: 15px; font-weight: 700;
        box-shadow: 0 8px 20px rgba(14, 124, 102, 0.32); cursor: pointer;
      }
    }
  `,
})
export class PosRegisterComponent implements OnDestroy {
  @ViewChild('searchInput') searchInput?: ElementRef<HTMLInputElement>;

  private readonly posApi = inject(PosApiService);
  private readonly tr = inject(TranslateService);
  readonly auth = inject(AuthService);
  readonly tenant = inject(TenantService);
  readonly i18n = inject(I18nService);

  readonly loading = signal(true);
  readonly busy = signal(false);
  readonly errorMsg = signal('');
  readonly registers = signal<PosRegister[]>([]);
  readonly selectedRegisterId = signal('');
  readonly activeShift = signal<PosShift | null>(null);
  readonly catalog = signal<PosCatalogItem[]>([]);
  readonly cart = signal<CartLine[]>([]);
  readonly checkoutSale = signal<PosSale | null>(null);
  readonly completedSale = signal<PosSale | null>(null);
  readonly payMethod = signal<'cash' | 'card'>('cash');
  readonly mobileCartOpen = signal(false);
  readonly closeShiftOpen = signal(false);
  readonly uncertainKey = signal('');

  openingFloat = '50.00';
  searchQuery = '';
  payAmount = '0.00';
  cashTendered = '';
  countedCash = '0.00';
  discrepancyNote = '';

  private searchTimer: ReturnType<typeof setTimeout> | null = null;
  private subs: Subscription[] = [];
  private lastSaleKey = '';

  readonly activeRegister = computed(
    () => this.registers().find((r) => r.id === this.selectedRegisterId()) ?? this.registers()[0] ?? null
  );
  readonly cartCount = computed(() => this.cart().reduce((acc, l) => acc + l.qty, 0));
  readonly cartTotalCents = computed(() =>
    this.cart().reduce((acc, l) => acc + centsOf(l.item.retail_price) * BigInt(l.qty), 0n)
  );
  readonly cartTotalStr = computed(() => centsToStr(this.cartTotalCents()));

  constructor() {
    effect(() => {
      const branch = this.tenant.activeBranch();
      if (!branch) return;
      this.loadRegisters(branch.id);
    });
  }

  ngOnDestroy(): void {
    if (this.searchTimer) clearTimeout(this.searchTimer);
    this.subs.forEach((s) => s.unsubscribe());
  }

  private loadRegisters(branchId: string): void {
    this.loading.set(true);
    this.errorMsg.set('');
    this.checkoutSale.set(null);
    this.completedSale.set(null);
    this.cart.set([]);
    this.posApi.getRegisters(branchId).subscribe({
      next: (regs) => {
        this.registers.set(regs);
        if (regs.length > 0) {
          this.selectedRegisterId.set(regs[0].id);
          this.loadShiftAndCatalog(regs[0].id);
        } else {
          this.activeShift.set(null);
          this.loading.set(false);
        }
      },
      error: (err) => {
        this.errorMsg.set(this.msg(err));
        this.loading.set(false);
      },
    });
  }

  onRegisterChange(regId: string): void {
    this.selectedRegisterId.set(regId);
    this.cart.set([]);
    this.checkoutSale.set(null);
    this.completedSale.set(null);
    this.loadShiftAndCatalog(regId);
  }

  private loadShiftAndCatalog(regId: string): void {
    this.loading.set(true);
    this.posApi.getActiveShift(regId).subscribe({
      next: (res) => {
        this.activeShift.set(res.shift);
        this.loading.set(false);
        if (res.shift) {
          this.loadCatalog();
        }
      },
      error: (err) => {
        this.errorMsg.set(this.msg(err));
        this.loading.set(false);
      },
    });
  }

  loadCatalog(): void {
    const regId = this.selectedRegisterId();
    if (!regId) return;
    this.posApi.getCatalog({ register_id: regId, search: this.searchQuery.trim(), page_size: 40 }).subscribe({
      next: (res) => this.catalog.set(res.results),
      error: (err) => this.errorMsg.set(this.msg(err)),
    });
  }

  onSearchChange(): void {
    if (this.searchTimer) clearTimeout(this.searchTimer);
    this.searchTimer = setTimeout(() => this.loadCatalog(), 160);
  }

  onScanEnter(ev: Event): void {
    ev.preventDefault();
    const q = this.searchQuery.trim();
    if (!q) return;
    this.posApi.getCatalog({ register_id: this.selectedRegisterId(), search: q, page_size: 10 }).subscribe({
      next: (res) => {
        const exact = res.results.find((it) => it.exact_match) ?? (res.results.length === 1 ? res.results[0] : null);
        if (exact && !(exact.track_inventory && this.isOutOfStock(exact))) {
          this.addToCart(exact);
          this.searchQuery = '';
          this.loadCatalog();
        } else {
          this.catalog.set(res.results);
        }
      },
      error: (err) => this.errorMsg.set(this.msg(err)),
    });
  }

  submitOpenShift(): void {
    const regId = this.selectedRegisterId();
    if (!regId) return;
    this.busy.set(true);
    this.errorMsg.set('');
    this.posApi.openShift({
      register_id: regId,
      opening_float: (this.openingFloat || '0').replace(',', '.'),
      idempotency_key: genKey('open'),
    }).subscribe({
      next: (sh) => {
        this.activeShift.set(sh);
        this.busy.set(false);
        this.loadCatalog();
      },
      error: (err) => {
        const body = (err as { error?: { code?: string; open_draft_sales_count?: number } })?.error;
        if (body?.code === 'open_draft_sales') {
          this.refreshActiveShift();
          const count = body.open_draft_sales_count ?? 1;
          const lang = this.i18n.currentLang();
          this.errorMsg.set(
            lang === 'az'
              ? `Açıq qaralama qəbzlər: ${count}. Növbəni bağlamazdan əvvəl bitirin və ya ləğv edin.`
              : lang === 'en'
                ? `Open draft sales: ${count}. Complete or cancel them before closing the shift.`
                : `Открытых черновиков чеков: ${count}. Завершите или отмените их перед закрытием смены.`
          );
        } else {
          this.errorMsg.set(this.msg(err));
        }
        this.busy.set(false);
      },
    });
  }

  isOutOfStock(item: PosCatalogItem): boolean {
    if (!item.track_inventory) return false;
    return Number(item.available_qty ?? '0') <= 0;
  }

  addToCart(item: PosCatalogItem): void {
    if (this.checkoutSale() || this.completedSale()) return;
    this.errorMsg.set('');
    const list = [...this.cart()];
    const idx = list.findIndex((l) => l.item.variant_id === item.variant_id);
    if (idx >= 0) {
      const nextQty = list[idx].qty + 1;
      if (item.track_inventory && item.available_qty !== null && nextQty > Number(item.available_qty)) {
        this.errorMsg.set(`${item.sku}: max ${formatQty(item.available_qty, this.i18n.currentLang())}`);
        return;
      }
      list[idx] = { ...list[idx], qty: nextQty };
    } else {
      list.push({ item, qty: 1 });
    }
    this.cart.set(list);
  }

  stepQty(variantId: string, delta: number): void {
    const list = this.cart()
      .map((l) => (l.item.variant_id === variantId ? { ...l, qty: l.qty + delta } : l))
      .filter((l) => l.qty > 0);
    this.cart.set(list);
  }

  removeLine(variantId: string): void {
    this.cart.set(this.cart().filter((l) => l.item.variant_id !== variantId));
  }

  clearCart(): void {
    this.cart.set([]);
  }

  proceedToCheckout(): void {
    const sh = this.activeShift();
    if (!sh || this.cart().length === 0) return;
    this.busy.set(true);
    this.errorMsg.set('');
    this.uncertainKey.set('');
    const key = genKey('sale');
    this.lastSaleKey = key;
    this.posApi.createSale({
      shift_id: sh.id,
      lines: this.cart().map((l) => ({ variant_id: l.item.variant_id, qty: String(l.qty) })),
      idempotency_key: key,
    }).subscribe({
      next: (sale) => {
        this.checkoutSale.set(sale);
        this.payMethod.set('cash');
        this.payAmount = sale.balance_due;
        this.cashTendered = '';
        this.busy.set(false);
        this.mobileCartOpen.set(true);
        this.loadCatalog();
      },
      error: (err) => {
        const parsed = parseApiError(err, this.tr.instant('COMMON.ERROR_GENERIC'), this.tr.instant('COMMON.NETWORK_ERROR'));
        if (parsed.isNetwork) {
          this.uncertainKey.set(key);
        }
        this.errorMsg.set(parsed.message);
        this.busy.set(false);
      },
    });
  }

  setPayMethod(m: 'cash' | 'card'): void {
    this.payMethod.set(m);
    if (m === 'card') this.cashTendered = '';
  }

  previewChange(): bigint {
    if (this.payMethod() !== 'cash' || !this.cashTendered.trim()) return 0n;
    const diff = centsOf(this.cashTendered) - centsOf(this.payAmount);
    return diff > 0n ? diff : 0n;
  }

  hasPreviewChange(): boolean {
    return this.previewChange() > 0n;
  }

  submitPayment(): void {
    const sale = this.checkoutSale();
    if (!sale) return;
    this.busy.set(true);
    this.errorMsg.set('');
    this.uncertainKey.set('');
    const amt = (this.payAmount || '0').replace(',', '.');
    const method = this.payMethod();
    const payload: {
      method: 'cash' | 'card';
      amount: string;
      tendered_amount?: string;
      auto_complete: boolean;
      idempotency_key: string;
    } = {
      method,
      amount: amt,
      auto_complete: true,
      idempotency_key: genKey('pay'),
    };
    if (method === 'cash' && this.cashTendered.trim()) {
      payload.tendered_amount = this.cashTendered.replace(',', '.');
    }
    this.posApi.addPayment(sale.id, payload).subscribe({
      next: (updated) => {
        this.busy.set(false);
        this.refreshActiveShift();
        if (updated.status === 'completed') {
          this.checkoutSale.set(null);
          this.completedSale.set(updated);
          this.cart.set([]);
          this.loadCatalog();
        } else {
          this.checkoutSale.set(updated);
          this.payAmount = updated.balance_due;
          this.cashTendered = '';
        }
      },
      error: (err) => {
        const parsed = parseApiError(err, this.tr.instant('COMMON.ERROR_GENERIC'), this.tr.instant('COMMON.NETWORK_ERROR'));
        if (parsed.isNetwork && this.lastSaleKey) {
          this.uncertainKey.set(this.lastSaleKey);
        }
        this.errorMsg.set(parsed.message);
        this.busy.set(false);
      },
    });
  }

  checkUncertainSale(): void {
    const key = this.uncertainKey();
    if (!key) return;
    this.posApi.getSaleByKey(key).subscribe({
      next: (sale) => {
        this.uncertainKey.set('');
        this.errorMsg.set('');
        this.refreshActiveShift();
        if (sale.status === 'completed') {
          this.checkoutSale.set(null);
          this.completedSale.set(sale);
          this.cart.set([]);
        } else {
          this.checkoutSale.set(sale);
          this.payAmount = sale.balance_due;
        }
        this.loadCatalog();
      },
      error: (err) => this.errorMsg.set(this.msg(err)),
    });
  }

  cancelCheckoutSale(): void {
    const sale = this.checkoutSale();
    if (!sale) return;
    this.busy.set(true);
    this.posApi.cancelSale(sale.id, 'Cancelled from POS register', genKey('canc')).subscribe({
      next: () => {
        this.checkoutSale.set(null);
        this.cart.set([]);
        this.busy.set(false);
        this.refreshActiveShift();
        this.loadCatalog();
      },
      error: (err) => {
        this.errorMsg.set(this.msg(err));
        this.busy.set(false);
      },
    });
  }

  startNewSale(): void {
    this.completedSale.set(null);
    this.checkoutSale.set(null);
    this.cart.set([]);
    this.mobileCartOpen.set(false);
    this.errorMsg.set('');
    setTimeout(() => this.searchInput?.nativeElement.focus(), 50);
  }

  openCloseShiftModal(): void {
    const sh = this.activeShift();
    if (!sh) return;
    this.countedCash = sh.expected_cash;
    this.discrepancyNote = '';
    this.closeShiftOpen.set(true);
  }

  closeDiscrepancyCents(): bigint {
    const sh = this.activeShift();
    if (!sh) return 0n;
    return centsOf(this.countedCash || '0') - centsOf(sh.expected_cash);
  }

  hasCloseDiscrepancy(): boolean {
    return this.closeDiscrepancyCents() !== 0n;
  }

  submitCloseShift(): void {
    const sh = this.activeShift();
    if (!sh) return;
    this.busy.set(true);
    this.errorMsg.set('');
    this.posApi.closeShift(sh.id, {
      counted_cash: (this.countedCash || '0').replace(',', '.'),
      discrepancy_note: this.discrepancyNote.trim(),
      idempotency_key: genKey('close'),
    }).subscribe({
      next: () => {
        this.closeShiftOpen.set(false);
        this.activeShift.set(null);
        this.cart.set([]);
        this.checkoutSale.set(null);
        this.completedSale.set(null);
        this.busy.set(false);
      },
      error: (err) => {
        this.errorMsg.set(this.msg(err));
        this.busy.set(false);
      },
    });
  }

  private refreshActiveShift(): void {
    const regId = this.selectedRegisterId();
    if (!regId) return;
    this.posApi.getActiveShift(regId).subscribe({
      next: (res) => this.activeShift.set(res.shift),
    });
  }

  money(v: string | null | undefined): string {
    return formatMoney(v, this.i18n.currentLang());
  }

  qty(v: string | null | undefined): string {
    return formatQty(v, this.i18n.currentLang());
  }

  centsStr(c: bigint): string {
    return centsToStr(c);
  }

  hasPositive(v: string | null | undefined): boolean {
    return centsOf(v ?? '0') > 0n;
  }

  dt(v: string | null | undefined): string {
    return formatDateTime(v, this.i18n.currentLang());
  }

  private msg(err: unknown): string {
    return parseApiError(err, this.tr.instant('COMMON.ERROR_GENERIC'), this.tr.instant('COMMON.NETWORK_ERROR')).message;
  }
}
