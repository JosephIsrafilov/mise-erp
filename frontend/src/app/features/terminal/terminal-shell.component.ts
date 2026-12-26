import { Component, OnDestroy, OnInit, computed, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { Router, RouterLink } from '@angular/router';
import { TranslatePipe } from '@ngx-translate/core';

import { AuthService } from '../../core/auth.service';
import { I18nService } from '../../core/i18n.service';
import { PosApiService } from '../../core/pos-api.service';
import { PosRegister, PosShift } from '../../core/pos.models';
import { RestaurantApiService } from '../../core/restaurant-api.service';
import {
  DiningTable,
  DiningZone,
  OrderType,
  RestaurantOrder,
  TerminalMenuItem,
  TerminalSseEvent,
  UpsellItem,
  VoiceOrderResponse,
} from '../../core/restaurant.models';
import { TenantService } from '../../core/tenant.service';
import { formatCents, isSuspiciousQty, parseCents } from '../../core/terminal.logic';
import { CheckoutSheetComponent, CheckoutSubmitEvent } from './checkout-sheet.component';
import { ManagerPinModalComponent } from './manager-pin-modal.component';
import { ModifierSelectionResult, ModifierSheetComponent } from './modifier-sheet.component';
import { TableMapComponent } from './table-map.component';
import { VoiceOrderModalComponent } from './voice-order-modal.component';

interface DraftLine {
  localId: string;
  item: TerminalMenuItem;
  qty: number;
  modifierIds: string[];
  modifierNames: string[];
  unitPrice: string;
  guestNo: number;
  courseNo: number;
  notes: string;
}

function makeKey(prefix: string): string {
  const rand = typeof crypto !== 'undefined' && crypto.randomUUID ? crypto.randomUUID() : `${Date.now()}-${Math.random()}`;
  return `${prefix}-${rand}`;
}

@Component({
  selector: 'mise-terminal-shell',
  standalone: true,
  imports: [
    FormsModule,
    RouterLink,
    TranslatePipe,
    TableMapComponent,
    ModifierSheetComponent,
    CheckoutSheetComponent,
    ManagerPinModalComponent,
    VoiceOrderModalComponent,
  ],
  template: `
    <div class="term-root" data-testid="terminal-root">
      <!-- 1. PIN LOCK SCREEN (paired device, 1-second switch) -->
      @if (locked() || !auth.isAuthenticated()) {
        <div class="pin-screen" data-testid="terminal-pin-screen">
          <div class="pin-box">
            <div class="pin-brand">
              <div class="brand-badge">M</div>
              <div>
                <div class="pb-title">Mise Terminal</div>
                <div class="pb-sub">{{ restApi.getDeviceBranchName() || ('TERM.PIN_SUB' | translate) }}</div>
              </div>
            </div>

            <div class="pin-dots" data-testid="pin-dots">
              @for (i of [0,1,2,3]; track i) {
                <span class="dot" [class.filled]="pinInput().length > i"></span>
              }
            </div>

            @if (pinError()) {
              <div class="pin-err" data-testid="pin-error">{{ pinError() }}</div>
            }

            <div class="pin-pad">
              @for (k of ['1','2','3','4','5','6','7','8','9','C','0','OK']; track k) {
                <button
                  type="button"
                  class="pk"
                  [class.pk-ok]="k === 'OK'"
                  [class.pk-clear]="k === 'C'"
                  (click)="onPinKey(k)"
                  [attr.data-testid]="'pin-key-' + k"
                >{{ k }}</button>
              }
            </div>

            <div class="pin-hint">{{ 'TERM.PIN_DEMO_HINT' | translate }}</div>
            <div class="pin-links">
              <a routerLink="/login">{{ 'TERM.STANDARD_LOGIN' | translate }}</a>
            </div>
          </div>
        </div>
      } @else {
        <!-- 2. SLIM FULLSCREEN TOP BAR (48px) -->
        <header class="term-top">
          <div class="tt-left">
            <button type="button" class="top-chip" (click)="lockTerminal()" [title]="'TERM.LOCK_PIN' | translate" data-testid="terminal-lock-btn">
              <span class="live-dot" [class.on]="sseLive()"></span>
              <span class="staff-nm">{{ auth.currentUser()?.full_name }}</span>
              <span>🔒</span>
            </button>

            @if (isRestaurantMode()) {
              <div class="mode-seg">
                <button type="button" [class.active]="workMode() === 'counter'" (click)="setWorkMode('counter')" data-testid="mode-counter">
                  {{ 'TERM.COUNTER' | translate }}
                </button>
                <button type="button" [class.active]="workMode() === 'tables'" (click)="setWorkMode('tables')" data-testid="mode-tables">
                  {{ 'TERM.TABLES' | translate }}
                  @if (readyTablesCount() > 0) {
                    <span class="ready-cnt">{{ readyTablesCount() }}</span>
                  }
                </button>
              </div>
            } @else {
              <span class="retail-pill">{{ tenant.activeBranch()?.name }}</span>
            }
          </div>

          <div class="tt-right">
            @if (isRestaurantMode()) {
              <button type="button" class="icon-btn voice-top" (click)="voiceOpen.set(true)" [title]="'TERM.VOICE_TITLE' | translate" data-testid="terminal-voice-btn">
                🎤
              </button>
              <a routerLink="/kds" class="icon-btn" [title]="'NAV.KDS' | translate">🍳</a>
            }
            @if (!hasDeviceToken() && branchId()) {
              <button type="button" class="top-chip pair-btn" (click)="pairCurrentBrowser()" data-testid="terminal-pair-btn">
                📌 {{ 'TERM.PAIR_DEVICE' | translate }}
              </button>
            }
            @if (tenant.hasPermission('finance.view_reports') || tenant.hasPermission('catalog.manage')) {
              <a routerLink="/dashboard" class="icon-btn" [title]="'NAV.DASHBOARD' | translate">⚙</a>
            }
          </div>
        </header>

        <!-- Ready Notification Toast -->
        @if (readyToast()) {
          <div class="ready-banner" (click)="readyToast.set('')" data-testid="terminal-ready-toast">
            🔔 {{ readyToast() }}
          </div>
        }

        @if (errorMsg()) {
          <div class="term-err" (click)="errorMsg.set('')" data-testid="terminal-error">{{ errorMsg() }}</div>
        }

        @if (lastReceipt()) {
          <div class="receipt-overlay" (click)="lastReceipt.set(null)" data-testid="terminal-receipt-done">
            <div class="rec-card" (click)="$event.stopPropagation()">
              <div class="rec-ok">✓</div>
              <div class="rec-q">#{{ lastReceipt()!.queue_number }}</div>
              <div class="rec-num">{{ lastReceipt()!.sale_number }}</div>
              <div class="rec-sum">{{ lastReceipt()!.total_amount }} ₼</div>
              @if (hasPositiveAmount(lastReceipt()!.cash_change)) {
                <div class="rec-chg">{{ 'POS.CHANGE_DUE' | translate }}: {{ lastReceipt()!.cash_change }} ₼</div>
              }
              <button type="button" class="rec-btn" (click)="lastReceipt.set(null)" data-testid="receipt-next-btn">
                {{ 'POS.NEW_SALE' | translate }}
              </button>
            </div>
          </div>
        }

        <!-- 3. OPEN SHIFT GATE (integrated inside Terminal) -->
        @if (loading()) {
          <div class="center-state">{{ 'COMMON.LOADING' | translate }}</div>
        } @else if (!activeShift()) {
          <div class="shift-gate" data-testid="terminal-open-shift">
            <div class="sg-card">
              <h2>{{ 'POS.OPEN_SHIFT_TITLE' | translate }}</h2>
              <p>{{ activeRegister()?.name || tenant.activeBranch()?.name }}</p>
              <label>{{ 'POS.OPENING_FLOAT' | translate }} (₼)</label>
              <input class="sg-inp" type="text" inputmode="decimal" [(ngModel)]="openingFloat" data-testid="term-opening-float" />
              <button type="button" class="sg-btn" [disabled]="busy()" (click)="openShift()" data-testid="term-open-shift-btn">
                {{ 'POS.OPEN_SHIFT_BTN' | translate }}
              </button>
            </div>
          </div>
        } @else {
          <!-- 4. MAIN WORKSPACE (100dvh fixed grid, zero page scroll) -->
          <div class="term-body" [class.mobile-tab-menu]="mobileTab() === 'menu'" [class.mobile-tab-tables]="mobileTab() === 'tables'" [class.mobile-tab-cart]="mobileTab() === 'cart'">
            <!-- LEFT: CHECK / ORDER PANEL -->
            <aside class="check-pane" data-testid="terminal-check-pane">
              <div class="check-head">
                <div class="ch-title">
                  @if (activeOrder(); as ord) {
                    <span>{{ ord.table_name || ('#' + ord.queue_number) }}</span>
                    <span class="ord-badge">{{ ord.number }}</span>
                  } @else if (selectedTable(); as tbl) {
                    <span>{{ tbl.name }}</span>
                  } @else {
                    <span>{{ 'TERM.NEW_CHECK' | translate }}</span>
                  }
                </div>
                @if (isRestaurantMode()) {
                  <div class="ot-toggle">
                    <button type="button" [class.active]="orderType() === 'dine_in'" (click)="orderType.set('dine_in')" data-testid="ot-dine-in">
                      {{ 'TERM.DINE_IN' | translate }}
                    </button>
                    <button type="button" [class.active]="orderType() === 'takeaway'" (click)="orderType.set('takeaway')" data-testid="ot-takeaway">
                      {{ 'TERM.TAKEAWAY' | translate }}
                    </button>
                  </div>
                }
              </div>

              <div class="check-scroll">
                <!-- Existing server order lines -->
                @if (activeOrder(); as ord) {
                  @for (ln of ord.lines; track ln.id) {
                    @if (ln.kds_status !== 'voided') {
                      <div class="c-line srv" [class.ln-ready]="ln.kds_status === 'ready'" [attr.data-testid]="'order-line-' + ln.sku">
                        <div class="cl-main">
                          <div class="cl-name">
                            <strong>{{ stripQty(ln.qty) }}×</strong> {{ ln.product_name }}
                            <span class="kds-pill" [class]="'kp-' + ln.kds_status">{{ 'KDS.' + ln.kds_status.toUpperCase() | translate }}</span>
                          </div>
                          @if (ln.modifiers.length > 0) {
                            <div class="cl-mods">{{ modLabels(ln.modifiers) }}</div>
                          }
                        </div>
                        <div class="cl-right">
                          <span class="cl-price">{{ ln.unpaid_amount }} ₼</span>
                          @if (isZeroAmount(ln.settled_qty)) {
                            <button type="button" class="void-btn" (click)="requestVoidLine(ln.id, ln.kds_status)" [attr.data-testid]="'void-line-' + ln.sku">✕</button>
                          }
                        </div>
                      </div>
                    }
                  }
                }

                <!-- Draft unsent lines -->
                @for (d of draftLines(); track d.localId) {
                  <div class="c-line draft" [attr.data-testid]="'draft-line-' + d.item.sku">
                    <div class="cl-main">
                      <div class="cl-name"><strong>{{ d.qty }}×</strong> {{ d.item.product_name }}</div>
                      @if (d.modifierNames.length > 0) {
                        <div class="cl-mods">{{ d.modifierNames.join(', ') }}</div>
                      }
                    </div>
                    <div class="cl-qty">
                      <button type="button" (click)="stepDraft(d.localId, -1)">−</button>
                      <button type="button" (click)="stepDraft(d.localId, 1)">+</button>
                    </div>
                  </div>
                }

                @if (!activeOrder() && draftLines().length === 0) {
                  <div class="c-empty">{{ 'TERM.CART_EMPTY' | translate }}</div>
                }
              </div>

              <div class="check-foot">
                <div class="total-line">
                  <span>{{ 'COMMON.TOTAL' | translate }}</span>
                  <strong class="t-amt" data-testid="terminal-total">{{ combinedTotal() }} ₼</strong>
                </div>

                @if (isRestaurantMode()) {
                  <div class="action-grid">
                    @if (draftLines().length > 0) {
                      <button type="button" class="act-send" [disabled]="busy()" (click)="sendDraftToKitchen()" data-testid="terminal-send-kitchen-btn">
                        🍳 {{ 'TERM.SEND_KITCHEN' | translate }}
                      </button>
                    }
                    <button
                      type="button"
                      class="act-pay"
                      [disabled]="busy() || (!activeOrder() && draftLines().length === 0)"
                      (click)="openCheckout()"
                      data-testid="terminal-pay-btn"
                    >
                      {{ 'TERM.PAY_NOW' | translate }}
                    </button>
                  </div>
                } @else {
                  <button
                    type="button"
                    class="act-pay full"
                    [disabled]="busy() || draftLines().length === 0"
                    (click)="retailQuickCheckout()"
                    data-testid="terminal-retail-pay-btn"
                  >
                    {{ 'TERM.PAY_NOW' | translate }} · {{ combinedTotal() }} ₼
                  </button>
                }
              </div>
            </aside>

            <!-- RIGHT: TABLES OR MENU TILES -->
            <section class="main-pane">
              @if (isRestaurantMode() && workMode() === 'tables') {
                <div class="pane-scroll">
                  <mise-table-map
                    [zones]="zones()"
                    [selectedTableId]="selectedTable()?.id ?? null"
                    (tablePicked)="onTablePicked($event)"
                  />
                </div>
              } @else {
                <!-- Search / Barcode bar + Category Pills -->
                <div class="menu-controls">
                  <input
                    class="m-search"
                    type="text"
                    [(ngModel)]="searchText"
                    (ngModelChange)="onSearchInput()"
                    (keydown.enter)="onBarcodeEnter()"
                    [placeholder]="isRestaurantMode() ? ('TERM.SEARCH_MENU' | translate) : ('POS.SEARCH_PLACEHOLDER' | translate)"
                    data-testid="terminal-search"
                  />
                  @if (categories().length > 0) {
                    <div class="cat-pills">
                      <button type="button" [class.active]="selectedCategoryId() === ''" (click)="selectCategory('')">
                        {{ 'TERM.ALL' | translate }}
                      </button>
                      @for (c of categories(); track c.id) {
                        <button type="button" [class.active]="selectedCategoryId() === c.id" (click)="selectCategory(c.id)">
                          {{ c.label }}
                        </button>
                      }
                    </div>
                  }
                  <!-- Tier-1 1-Tap Upsell Strip -->
                  @if (upsellItems().length > 0 && isRestaurantMode()) {
                    <div class="upsell-strip" data-testid="terminal-upsell-strip">
                      <span class="up-lbl">⚡ {{ 'TERM.UPSELL' | translate }}</span>
                      @for (u of upsellItems(); track u.variant_id) {
                        <button type="button" class="up-chip" (click)="addUpsell(u)" [attr.data-testid]="'upsell-' + u.sku">
                          + {{ u.name }} <span>{{ u.retail_price }}₼</span>
                        </button>
                      }
                    </div>
                  }
                </div>

                <div class="pane-scroll">
                  <div class="menu-grid" data-testid="terminal-menu-grid">
                    @for (it of menuItems(); track it.variant_id) {
                      <button
                        type="button"
                        class="menu-tile"
                        [class.is-dish]="it.product_type === 'dish'"
                        [class.is-drink]="it.product_type === 'goods'"
                        [class.is-service]="!it.track_inventory && it.product_type !== 'dish'"
                        (click)="onTileTap(it)"
                        [attr.data-testid]="'menu-tile-' + it.sku"
                      >
                        <div class="mt-top">
                          <span class="mt-name">{{ it.product_name }}</span>
                          @if (it.available_portions !== null && it.available_portions !== undefined) {
                            <span class="mt-port" [class.low]="it.available_portions <= 5">{{ it.available_portions }}</span>
                          } @else if (it.track_inventory && it.available_qty !== null) {
                            <span class="mt-port">{{ stripQty(it.available_qty) }}</span>
                          }
                        </div>
                        <div class="mt-bot">
                          <strong class="mt-price">{{ it.retail_price }} ₼</strong>
                          @if (it.modifier_groups.length > 0) {
                            <span class="mt-mod-dot">•••</span>
                          }
                        </div>
                      </button>
                    }
                  </div>
                </div>
              }
            </section>
          </div>

          <!-- 5. MOBILE BOTTOM THUMB BAR (< 768px) -->
          <nav class="mob-nav" data-testid="terminal-mobile-nav">
            @if (isRestaurantMode()) {
              <button type="button" [class.active]="mobileTab() === 'tables'" (click)="mobileTab.set('tables'); workMode.set('tables')" data-testid="mob-tab-tables">
                <span>🪑</span>
                <small>{{ 'TERM.TABLES' | translate }}</small>
              </button>
            }
            <button type="button" [class.active]="mobileTab() === 'menu'" (click)="mobileTab.set('menu'); workMode.set('counter')" data-testid="mob-tab-menu">
              <span>🍔</span>
              <small>{{ 'TERM.MENU' | translate }}</small>
            </button>
            <button type="button" [class.active]="mobileTab() === 'cart'" (click)="mobileTab.set('cart')" data-testid="mob-tab-cart">
              <span>🧾</span>
              <small>{{ 'TERM.CHECK' | translate }} ({{ cartCount() }})</small>
            </button>
            @if (isRestaurantMode()) {
              <button type="button" (click)="voiceOpen.set(true)" data-testid="mob-tab-voice">
                <span>🎤</span>
                <small>{{ 'TERM.VOICE_SHORT' | translate }}</small>
              </button>
            }
          </nav>
        }
      }

      <!-- MODALS / SHEETS -->
      @if (modifierTarget(); as mt) {
        <mise-modifier-sheet
          [item]="mt"
          (added)="onModifierAdded($event)"
          (cancelled)="modifierTarget.set(null)"
        />
      }

      @if (checkoutOrder(); as co) {
        <mise-checkout-sheet
          [order]="co"
          [busy]="busy()"
          (submitted)="submitCheckout($event)"
          (cancelled)="checkoutOrder.set(null)"
        />
      }

      @if (voidTarget(); as vt) {
        <mise-manager-pin-modal
          [errorMsg]="voidError()"
          (confirmed)="submitManagerVoid($event)"
          (cancelled)="voidTarget.set(null); voidError.set('')"
        />
      }

      @if (voiceOpen() && branchId()) {
        <mise-voice-order-modal
          [branchId]="branchId()"
          (applied)="applyVoiceOrder($event)"
          (cancelled)="voiceOpen.set(false)"
        />
      }
    </div>
  `,
  styles: `
    .term-root {
      height: 100dvh; max-height: 100dvh; overflow: hidden;
      background: #0b1120; color: #f8fafc;
      display: flex; flex-direction: column;
      font-family: 'IBM Plex Sans', system-ui, sans-serif;
      user-select: none;
    }

    /* PIN SCREEN */
    .pin-screen { flex: 1; display: grid; place-items: center; padding: 16px; background: radial-gradient(circle at top, #132a2e 0%, #0b1120 65%); }
    .pin-box { width: min(340px, 100%); display: flex; flex-direction: column; gap: 16px; padding: 24px; border-radius: 24px; background: #0f172a; border: 1px solid #1e293b; box-shadow: 0 24px 60px rgba(0,0,0,0.45); }
    .pin-brand { display: flex; align-items: center; gap: 12px; }
    .brand-badge { width: 42px; height: 42px; border-radius: 12px; background: #0e7c66; display: grid; place-items: center; font-weight: 800; font-size: 20px; color: #fff; }
    .pb-title { font-size: 18px; font-weight: 700; }
    .pb-sub { font-size: 12.5px; color: #94a3b8; }
    .pin-dots { display: flex; justify-content: center; gap: 14px; padding: 8px 0; }
    .dot { width: 16px; height: 16px; border-radius: 99px; border: 2px solid #475569; }
    .dot.filled { background: #10b981; border-color: #10b981; }
    .pin-err { color: #fca5a5; text-align: center; font-size: 13px; }
    .pin-pad { display: grid; grid-template-columns: repeat(3, 1fr); gap: 10px; }
    .pk { min-height: 60px; border-radius: 14px; border: 1px solid #334155; background: #1e293b; color: #f8fafc; font-size: 22px; font-weight: 700; cursor: pointer; }
    .pk:active { transform: scale(0.95); background: #334155; }
    .pk-ok { background: #0e7c66; border-color: #10b981; font-size: 18px; }
    .pk-clear { color: #f59e0b; }
    .pin-hint { font-size: 11.5px; color: #64748b; text-align: center; }
    .pin-links { text-align: center; }
    .pin-links a { color: #5eead4; font-size: 13px; text-decoration: none; }

    /* TOP BAR */
    .term-top {
      height: 50px; flex-shrink: 0; padding: 0 10px;
      background: #0f172a; border-bottom: 1px solid #1e293b;
      display: flex; align-items: center; justify-content: space-between; gap: 8px;
    }
    .tt-left, .tt-right { display: flex; align-items: center; gap: 6px; min-width: 0; }
    .top-chip {
      display: inline-flex; align-items: center; gap: 6px;
      height: 34px; padding: 0 10px; border-radius: 99px;
      border: 1px solid #334155; background: #1e293b; color: #f8fafc;
      font-size: 12.5px; font-weight: 600; cursor: pointer; max-width: 170px;
    }
    .staff-nm { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    .live-dot { width: 8px; height: 8px; border-radius: 99px; background: #64748b; flex-shrink: 0; }
    .live-dot.on { background: #10b981; box-shadow: 0 0 8px #10b981; }
    .mode-seg { display: flex; background: #1e293b; border-radius: 10px; padding: 2px; border: 1px solid #334155; }
    .mode-seg button {
      height: 30px; padding: 0 10px; border-radius: 8px; border: none;
      background: transparent; color: #94a3b8; font-size: 12.5px; font-weight: 700; cursor: pointer;
      display: inline-flex; align-items: center; gap: 4px; white-space: nowrap;
    }
    .mode-seg button.active { background: #0e7c66; color: #fff; }
    .ready-cnt { background: #10b981; color: #052e16; font-size: 10.5px; padding: 1px 5px; border-radius: 99px; font-weight: 800; }
    .retail-pill { font-size: 12.5px; color: #94a3b8; font-weight: 600; }
    .icon-btn {
      width: 34px; height: 34px; border-radius: 10px;
      border: 1px solid #334155; background: #1e293b; color: #f8fafc;
      display: grid; place-items: center; text-decoration: none; font-size: 15px; cursor: pointer;
    }
    .voice-top { border-color: #2563eb; background: #172554; }
    .pair-btn { font-size: 11.5px; padding: 0 8px; }

    .ready-banner { background: #059669; color: #fff; padding: 10px 14px; font-weight: 700; font-size: 14px; text-align: center; cursor: pointer; }
    .term-err { background: #7f1d1d; color: #fecaca; padding: 8px 14px; font-size: 13px; text-align: center; cursor: pointer; }

    /* RECEIPT OVERLAY */
    .receipt-overlay { position: fixed; inset: 0; background: rgba(2,6,23,0.82); z-index: 110; display: grid; place-items: center; padding: 16px; }
    .rec-card { width: min(320px, 100%); background: #0f172a; border: 2px solid #10b981; border-radius: 22px; padding: 28px; text-align: center; display: flex; flex-direction: column; gap: 8px; }
    .rec-ok { width: 52px; height: 52px; margin: 0 auto; border-radius: 99px; background: #064e3b; color: #34d399; display: grid; place-items: center; font-size: 28px; font-weight: 800; }
    .rec-q { font-size: 46px; font-weight: 900; color: #34d399; font-family: 'IBM Plex Mono', monospace; }
    .rec-num { font-size: 13px; color: #94a3b8; font-family: 'IBM Plex Mono', monospace; }
    .rec-sum { font-size: 22px; font-weight: 700; }
    .rec-chg { font-size: 15px; color: #6ee7b7; }
    .rec-btn { margin-top: 10px; min-height: 48px; border-radius: 12px; border: none; background: #10b981; color: #052e16; font-weight: 800; font-size: 16px; cursor: pointer; }

    .center-state, .shift-gate { flex: 1; display: grid; place-items: center; padding: 20px; }
    .sg-card { width: min(380px, 100%); background: #0f172a; border: 1px solid #334155; border-radius: 20px; padding: 24px; display: flex; flex-direction: column; gap: 12px; }
    .sg-card h2 { margin: 0; color: #f8fafc; }
    .sg-card p { margin: 0; color: #94a3b8; font-size: 13px; }
    .sg-inp { min-height: 48px; border-radius: 12px; border: 1px solid #475569; background: #0b1120; color: #fff; font-size: 20px; font-family: 'IBM Plex Mono', monospace; padding: 0 12px; }
    .sg-btn { min-height: 52px; border-radius: 14px; border: none; background: #0e7c66; color: #fff; font-size: 16px; font-weight: 800; cursor: pointer; }

    /* MAIN SPLIT WORKSPACE */
    .term-body { flex: 1; min-height: 0; display: grid; grid-template-columns: 360px minmax(0, 1fr); gap: 0; overflow: hidden; }
    .check-pane { display: flex; flex-direction: column; min-height: 0; background: #0f172a; border-right: 1px solid #1e293b; }
    .check-head { padding: 10px 12px; border-bottom: 1px solid #1e293b; display: flex; justify-content: space-between; align-items: center; gap: 8px; }
    .ch-title { font-size: 16px; font-weight: 700; display: flex; align-items: center; gap: 6px; min-width: 0; }
    .ord-badge { font-size: 11px; color: #94a3b8; font-family: 'IBM Plex Mono', monospace; }
    .ot-toggle { display: flex; background: #1e293b; border-radius: 8px; padding: 2px; }
    .ot-toggle button { height: 28px; padding: 0 8px; border: none; border-radius: 6px; background: transparent; color: #94a3b8; font-size: 11.5px; font-weight: 700; cursor: pointer; white-space: nowrap; }
    .ot-toggle button.active { background: #2563eb; color: #fff; }

    .check-scroll { flex: 1; min-height: 0; overflow-y: auto; padding: 10px; display: flex; flex-direction: column; gap: 6px; }
    .c-empty { padding: 36px 12px; text-align: center; color: #64748b; font-size: 14px; }
    .c-line { display: flex; justify-content: space-between; align-items: center; gap: 8px; padding: 10px; border-radius: 10px; background: #1e293b; border: 1px solid #334155; }
    .c-line.draft { border-style: dashed; border-color: #3b82f6; background: #172554; }
    .c-line.ln-ready { border-color: #10b981; background: #064e3b; }
    .cl-main { min-width: 0; }
    .cl-name { font-size: 13.5px; display: flex; align-items: center; flex-wrap: wrap; gap: 6px; }
    .cl-mods { font-size: 11.5px; color: #94a3b8; margin-top: 2px; }
    .kds-pill { font-size: 10px; padding: 1px 6px; border-radius: 99px; font-weight: 700; background: #334155; color: #e2e8f0; }
    .kp-preparing { background: #92400e; color: #fde68a; }
    .kp-ready { background: #059669; color: #fff; }
    .cl-right { display: flex; align-items: center; gap: 6px; flex-shrink: 0; }
    .cl-price { font-family: 'IBM Plex Mono', monospace; font-size: 13.5px; font-weight: 700; }
    .void-btn { width: 28px; height: 28px; border-radius: 8px; border: 1px solid #7f1d1d; background: #450a0a; color: #fca5a5; cursor: pointer; }
    .cl-qty { display: flex; gap: 4px; }
    .cl-qty button { width: 32px; height: 32px; border-radius: 8px; border: 1px solid #475569; background: #0f172a; color: #fff; font-size: 16px; cursor: pointer; }

    .check-foot { padding: 12px; border-top: 1px solid #1e293b; background: #0b1120; display: flex; flex-direction: column; gap: 10px; }
    .total-line { display: flex; justify-content: space-between; align-items: baseline; }
    .t-amt { font-size: 24px; font-family: 'IBM Plex Mono', monospace; color: #34d399; }
    .action-grid { display: grid; grid-template-columns: 1fr 1fr; gap: 8px; }
    .act-send, .act-pay { min-height: 50px; border-radius: 12px; border: none; font-size: 14.5px; font-weight: 800; cursor: pointer; }
    .act-send { background: #f59e0b; color: #451a03; }
    .act-pay { background: #10b981; color: #052e16; }
    .act-pay.full { width: 100%; }
    .act-send:disabled, .act-pay:disabled { opacity: 0.45; cursor: not-allowed; }

    .main-pane { display: flex; flex-direction: column; min-height: 0; overflow: hidden; }
    .menu-controls { padding: 10px 12px 6px; display: flex; flex-direction: column; gap: 8px; flex-shrink: 0; }
    .m-search { width: 100%; min-height: 44px; border-radius: 12px; border: 1px solid #334155; background: #0f172a; color: #f8fafc; font-size: 15px; padding: 0 14px; box-sizing: border-box; }
    .cat-pills { display: flex; gap: 8px; overflow-x: auto; padding-bottom: 2px; }
    .cat-pills button { min-height: 36px; padding: 0 14px; border-radius: 99px; border: 1px solid #334155; background: #1e293b; color: #cbd5e1; font-weight: 600; font-size: 13px; white-space: nowrap; cursor: pointer; }
    .cat-pills button.active { background: #0e7c66; border-color: #10b981; color: #fff; }
    .upsell-strip { display: flex; align-items: center; gap: 6px; overflow-x: auto; padding: 4px 0; }
    .up-lbl { font-size: 11px; color: #fbbf24; font-weight: 700; white-space: nowrap; }
    .up-chip { min-height: 34px; padding: 0 10px; border-radius: 10px; border: 1px solid #b45309; background: #451a03; color: #fef3c7; font-size: 12px; font-weight: 600; white-space: nowrap; cursor: pointer; }
    .up-chip span { color: #fcd34d; font-family: 'IBM Plex Mono', monospace; }

    .pane-scroll { flex: 1; min-height: 0; overflow-y: auto; padding: 10px 12px 16px; }
    .menu-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(150px, 1fr)); gap: 10px; }
    .menu-tile {
      display: flex; flex-direction: column; justify-content: space-between;
      min-height: 104px; padding: 12px; border-radius: 14px;
      border: 2px solid #334155; background: #172033; color: #f8fafc;
      text-align: left; cursor: pointer;
    }
    .menu-tile:active { transform: scale(0.96); }
    .menu-tile.is-dish { border-top: 4px solid #f59e0b; }
    .menu-tile.is-drink { border-top: 4px solid #38bdf8; }
    .menu-tile.is-service { border-top: 4px solid #a78bfa; }
    .mt-top { display: flex; justify-content: space-between; align-items: flex-start; gap: 6px; }
    .mt-name { font-size: 14.5px; font-weight: 700; line-height: 1.2; }
    .mt-port { font-size: 11px; font-weight: 700; padding: 2px 6px; border-radius: 99px; background: #0f172a; color: #6ee7b7; font-family: 'IBM Plex Mono', monospace; flex-shrink: 0; }
    .mt-port.low { background: #7f1d1d; color: #fecaca; }
    .mt-bot { display: flex; justify-content: space-between; align-items: baseline; }
    .mt-price { font-size: 17px; color: #34d399; font-family: 'IBM Plex Mono', monospace; }
    .mt-mod-dot { font-size: 12px; color: #fbbf24; }

    .mob-nav { display: none; }

    @media (max-width: 767px) {
      .term-body { grid-template-columns: 1fr; }
      .term-body.mobile-tab-menu .check-pane { display: none; }
      .term-body.mobile-tab-tables .check-pane { display: none; }
      .term-body.mobile-tab-cart .main-pane { display: none; }
      .mob-nav {
        display: flex; flex-shrink: 0;
        background: #0f172a; border-top: 1px solid #1e293b;
        padding-bottom: env(safe-area-inset-bottom, 0px);
      }
      .mob-nav button {
        flex: 1; height: 58px; border: none; background: transparent; color: #94a3b8;
        display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 2px;
        font-size: 18px; cursor: pointer;
      }
      .mob-nav button small { font-size: 11px; font-weight: 600; }
      .mob-nav button.active { color: #34d399; }
      .pair-btn, .voice-top { display: none; }
      .menu-grid { grid-template-columns: repeat(2, 1fr); }
    }
  `,
})
export class TerminalShellComponent implements OnInit, OnDestroy {
  readonly auth = inject(AuthService);
  readonly tenant = inject(TenantService);
  readonly i18n = inject(I18nService);
  readonly restApi = inject(RestaurantApiService);
  private readonly posApi = inject(PosApiService);
  private readonly router = inject(Router);

  readonly locked = signal(false);
  readonly pinInput = signal('');
  readonly pinError = signal('');
  readonly sseLive = signal(false);
  readonly loading = signal(true);
  readonly busy = signal(false);
  readonly errorMsg = signal('');
  readonly readyToast = signal('');

  readonly registers = signal<PosRegister[]>([]);
  readonly activeRegister = signal<PosRegister | null>(null);
  readonly activeShift = signal<PosShift | null>(null);
  readonly zones = signal<DiningZone[]>([]);
  readonly menuItems = signal<TerminalMenuItem[]>([]);
  readonly upsellItems = signal<UpsellItem[]>([]);
  readonly selectedCategoryId = signal('');
  readonly workMode = signal<'counter' | 'tables'>('counter');
  readonly mobileTab = signal<'tables' | 'menu' | 'cart'>('menu');
  readonly orderType = signal<OrderType>('dine_in');
  readonly selectedTable = signal<DiningTable | null>(null);
  readonly activeOrder = signal<RestaurantOrder | null>(null);
  readonly draftLines = signal<DraftLine[]>([]);

  readonly modifierTarget = signal<TerminalMenuItem | null>(null);
  readonly checkoutOrder = signal<RestaurantOrder | null>(null);
  readonly voidTarget = signal<{ lineId: string; status: string } | null>(null);
  readonly voidError = signal('');
  readonly voiceOpen = signal(false);
  readonly lastReceipt = signal<{ sale_number: string; queue_number: number; total_amount: string; cash_change: string } | null>(null);

  openingFloat = '50.00';
  searchText = '';
  private sseCleanup: (() => void) | null = null;
  private searchTimer: ReturnType<typeof setTimeout> | null = null;

  readonly hasDeviceToken = computed(() => Boolean(this.restApi.deviceToken()));
  readonly branchId = computed(() => this.tenant.activeBranch()?.id ?? this.restApi.getDeviceBranchId() ?? '');
  readonly isRestaurantMode = computed(() => {
    const mode = this.tenant.activeBranch()?.business_profile?.mode;
    return mode === 'restaurant' || mode === 'hybrid';
  });
  readonly readyTablesCount = computed(() =>
    this.zones().flatMap((z) => z.tables).filter((t) => t.visual_status === 'ready').length
  );
  readonly categories = computed(() => {
    const seen = new Map<string, string>();
    for (const it of this.menuItems()) {
      if (it.category_id && !seen.has(it.category_id)) {
        seen.set(it.category_id, it.category_name_i18n ? this.i18n.pick(it.category_name_i18n, '') : '');
      }
    }
    return Array.from(seen.entries()).map(([id, label]) => ({ id, label }));
  });
  readonly cartCount = computed(() => {
    const draft = this.draftLines().reduce((a, l) => a + l.qty, 0);
    const srv = (this.activeOrder()?.lines ?? []).filter((l) => l.kds_status !== 'voided').length;
    return draft + srv;
  });
  readonly combinedTotal = computed(() => {
    let sum = parseCents(this.activeOrder()?.unpaid_amount ?? '0');
    for (const d of this.draftLines()) {
      sum += parseCents(d.unitPrice) * BigInt(d.qty);
    }
    return formatCents(sum);
  });

  ngOnInit(): void {
    if (!this.auth.isAuthenticated()) {
      this.locked.set(true);
      this.loading.set(false);
      return;
    }
    if (!this.tenant.loaded()) {
      this.tenant.loadContext().subscribe({
        next: () => this.bootstrapBranch(),
        error: () => this.loading.set(false),
      });
    } else {
      this.bootstrapBranch();
    }
  }

  ngOnDestroy(): void {
    this.sseCleanup?.();
    if (this.searchTimer) clearTimeout(this.searchTimer);
  }

  private bootstrapBranch(): void {
    const bid = this.branchId();
    if (!bid) {
      this.loading.set(false);
      return;
    }
    this.loading.set(true);
    this.posApi.getRegisters(bid).subscribe({
      next: (regs) => {
        this.registers.set(regs);
        const reg = regs[0] ?? null;
        this.activeRegister.set(reg);
        if (reg) {
          this.posApi.getActiveShift(reg.id).subscribe({
            next: (res) => {
              this.activeShift.set(res.shift);
              this.loading.set(false);
              this.refreshMenu();
              if (this.isRestaurantMode()) {
                this.refreshTables();
                this.refreshUpsell();
              }
              this.connectSse(bid);
            },
            error: () => this.loading.set(false),
          });
        } else {
          this.loading.set(false);
        }
      },
      error: (err) => {
        this.errorMsg.set(String(err?.error?.detail ?? 'Error'));
        this.loading.set(false);
      },
    });
  }

  private connectSse(branchId: string): void {
    this.sseCleanup?.();
    this.sseCleanup = this.restApi.openBranchSse(
      branchId,
      (ev: TerminalSseEvent) => {
        if (ev.type === 'kds_line_ready') {
          const pname = String(ev.data['product_name'] ?? '');
          const qn = String(ev.data['queue_number'] ?? '');
          this.readyToast.set(`#${qn} · ${pname} — готово!`);
          this.playReadyFeedback();
        }
        if (this.isRestaurantMode()) {
          this.refreshTables();
          if (this.activeOrder()) {
            this.reloadOrder(this.activeOrder()!.id);
          }
        }
      },
      (live) => this.sseLive.set(live)
    );
  }

  private playReadyFeedback(): void {
    try {
      navigator.vibrate?.([120, 60, 120]);
      const ctx = new AudioContext();
      const osc = ctx.createOscillator();
      osc.frequency.value = 880;
      osc.connect(ctx.destination);
      osc.start();
      osc.stop(ctx.currentTime + 0.14);
    } catch {
      // silent fallback
    }
  }

  refreshMenu(): void {
    const reg = this.activeRegister();
    const bid = this.branchId();
    if (!bid) return;
    this.restApi.getCatalog({
      branch_id: reg ? undefined : bid,
      register_id: reg?.id,
      search: this.searchText.trim() || undefined,
      category_id: this.selectedCategoryId() || undefined,
    }).subscribe({
      next: (res) => this.menuItems.set(res.results),
      error: () => undefined,
    });
  }

  refreshTables(): void {
    const bid = this.branchId();
    if (!bid) return;
    this.restApi.getTables(bid).subscribe({
      next: (res) => this.zones.set(res.zones),
      error: () => undefined,
    });
  }

  refreshUpsell(): void {
    const bid = this.branchId();
    if (!bid) return;
    const ids = this.draftLines().map((d) => d.item.variant_id);
    this.restApi.getUpsell(bid, ids).subscribe({
      next: (res) => this.upsellItems.set(res.items),
      error: () => undefined,
    });
  }

  onSearchInput(): void {
    if (this.searchTimer) clearTimeout(this.searchTimer);
    this.searchTimer = setTimeout(() => this.refreshMenu(), 160);
  }

  onBarcodeEnter(): void {
    const q = this.searchText.trim();
    if (!q) return;
    const exact = this.menuItems().find((it) => it.sku.toLowerCase() === q.toLowerCase() || it.barcodes.includes(q));
    if (exact) {
      this.onTileTap(exact);
      this.searchText = '';
      this.refreshMenu();
    }
  }

  selectCategory(id: string): void {
    this.selectedCategoryId.set(id);
    this.refreshMenu();
  }

  setWorkMode(m: 'counter' | 'tables'): void {
    this.workMode.set(m);
    if (m === 'counter') {
      this.selectedTable.set(null);
      this.activeOrder.set(null);
    } else {
      this.refreshTables();
    }
  }

  onTablePicked(tbl: DiningTable): void {
    this.selectedTable.set(tbl);
    this.orderType.set('dine_in');
    this.draftLines.set([]);
    if (tbl.open_order_id) {
      this.reloadOrder(tbl.open_order_id);
    } else {
      this.activeOrder.set(null);
    }
    this.workMode.set('counter');
    this.mobileTab.set('menu');
  }

  private reloadOrder(orderId: string): void {
    this.restApi.getOrder(orderId).subscribe({
      next: (ord) => this.activeOrder.set(ord),
      error: () => undefined,
    });
  }

  onTileTap(item: TerminalMenuItem): void {
    if (item.modifier_groups && item.modifier_groups.length > 0) {
      this.modifierTarget.set(item);
      return;
    }
    this.pushDraftLine(item, 1, [], [], item.retail_price, 1, 1, '');
  }

  onModifierAdded(res: ModifierSelectionResult): void {
    this.modifierTarget.set(null);
    this.pushDraftLine(res.item, res.qty, res.modifierIds, res.modifierNames, res.unitPrice, res.guestNo, res.courseNo, res.notes);
  }

  addUpsell(u: UpsellItem): void {
    const match = this.menuItems().find((m) => m.variant_id === u.variant_id);
    if (match) {
      this.pushDraftLine(match, 1, [], [], match.retail_price, 1, 1, '');
    } else {
      const synth: TerminalMenuItem = {
        variant_id: u.variant_id,
        product_id: u.product_id,
        product_name: u.name,
        variant_name: u.name,
        sku: u.sku,
        barcodes: [],
        exact_match: false,
        product_type: 'goods',
        category_id: null,
        category_name_i18n: null,
        track_inventory: true,
        uom_symbol: 'шт',
        retail_price: u.retail_price,
        on_hand_qty: null,
        available_qty: null,
        has_recipe: false,
        prep_station: 'bar',
        available_portions: null,
        modifier_groups: [],
      };
      this.pushDraftLine(synth, 1, [], [], u.retail_price, 1, 1, '');
    }
  }

  private pushDraftLine(
    item: TerminalMenuItem,
    qty: number,
    modifierIds: string[],
    modifierNames: string[],
    unitPrice: string,
    guestNo: number,
    courseNo: number,
    notes: string
  ): void {
    if (isSuspiciousQty(qty)) {
      this.errorMsg.set(`Проверьте количество: ${qty}× ${item.product_name}`);
    }
    this.draftLines.update((list) => [
      ...list,
      { localId: makeKey('ln'), item, qty, modifierIds, modifierNames, unitPrice, guestNo, courseNo, notes },
    ]);
    if (this.isRestaurantMode()) this.refreshUpsell();
  }

  stepDraft(localId: string, delta: number): void {
    this.draftLines.update((list) =>
      list
        .map((l) => (l.localId === localId ? { ...l, qty: l.qty + delta } : l))
        .filter((l) => l.qty > 0)
    );
  }

  openShift(): void {
    const reg = this.activeRegister();
    if (!reg) return;
    this.busy.set(true);
    this.posApi.openShift({
      register_id: reg.id,
      opening_float: (this.openingFloat || '0').replace(',', '.'),
      idempotency_key: makeKey('open'),
    }).subscribe({
      next: (sh) => {
        this.activeShift.set(sh);
        this.busy.set(false);
        this.refreshMenu();
      },
      error: (err) => {
        this.errorMsg.set(String(err?.error?.detail ?? 'Error'));
        this.busy.set(false);
      },
    });
  }

  private draftPayloadLines() {
    return this.draftLines().map((d) => ({
      variant_id: d.item.variant_id,
      qty: String(d.qty),
      modifier_ids: d.modifierIds,
      guest_no: d.guestNo,
      course_no: d.courseNo,
      notes: d.notes,
    }));
  }

  sendDraftToKitchen(): void {
    const bid = this.branchId();
    if (!bid || this.draftLines().length === 0) return;
    this.busy.set(true);
    this.errorMsg.set('');

    const cur = this.activeOrder();
    if (cur) {
      this.restApi.addOrderLines(cur.id, this.draftPayloadLines()).subscribe({
        next: () => {
          this.draftLines.set([]);
          this.restApi.sendToKitchen(cur.id).subscribe({
            next: (updated) => {
              this.activeOrder.set(updated);
              this.busy.set(false);
              this.refreshTables();
            },
            error: (e) => {
              this.errorMsg.set(String(e?.error?.detail ?? 'Error'));
              this.busy.set(false);
            },
          });
        },
        error: (e) => {
          this.errorMsg.set(String(e?.error?.detail ?? 'Error'));
          this.busy.set(false);
        },
      });
    } else {
      this.restApi.createOrder({
        branch_id: bid,
        register_id: this.activeRegister()?.id,
        table_id: this.selectedTable()?.id ?? null,
        order_type: this.orderType(),
        send_to_kitchen: true,
        idempotency_key: makeKey('ord'),
        lines: this.draftPayloadLines(),
      }).subscribe({
        next: (ord) => {
          this.draftLines.set([]);
          this.activeOrder.set(ord);
          this.busy.set(false);
          this.refreshTables();
          this.refreshMenu();
        },
        error: (e) => {
          this.errorMsg.set(String(e?.error?.detail ?? 'Error'));
          this.busy.set(false);
        },
      });
    }
  }

  openCheckout(): void {
    const existing = this.activeOrder();
    if (this.draftLines().length > 0 && !existing) {
      this.busy.set(true);
      this.restApi
        .createOrder({
          branch_id: this.branchId(),
          register_id: this.activeRegister()?.id,
          table_id: this.selectedTable()?.id ?? null,
          order_type: this.orderType(),
          send_to_kitchen: false,
          idempotency_key: makeKey('ord'),
          lines: this.draftPayloadLines(),
        })
        .subscribe({
          next: (ord) => {
            this.draftLines.set([]);
            this.activeOrder.set(ord);
            this.checkoutOrder.set(ord);
            this.busy.set(false);
          },
          error: (e) => {
            this.errorMsg.set(String(e?.error?.detail ?? 'Error'));
            this.busy.set(false);
          },
        });
    } else if (existing && this.draftLines().length > 0) {
      this.busy.set(true);
      this.restApi.addOrderLines(existing.id, this.draftPayloadLines()).subscribe({
        next: (updated) => {
          this.draftLines.set([]);
          this.activeOrder.set(updated);
          this.checkoutOrder.set(updated);
          this.busy.set(false);
        },
        error: (e) => {
          this.errorMsg.set(String(e?.error?.detail ?? 'Error'));
          this.busy.set(false);
        },
      });
    } else if (existing) {
      this.checkoutOrder.set(existing);
    }
  }

  submitCheckout(ev: CheckoutSubmitEvent): void {
    const ord = this.checkoutOrder();
    if (!ord) return;
    this.busy.set(true);
    this.restApi.checkoutOrder(ord.id, {
      mode: ev.mode,
      guest_no: ev.guest_no,
      payments: ev.payments,
      idempotency_key: makeKey('pay'),
    }).subscribe({
      next: (res) => {
        this.checkoutOrder.set(null);
        this.busy.set(false);
        this.lastReceipt.set({
          sale_number: res.sale_number,
          queue_number: res.queue_number,
          total_amount: res.total_amount,
          cash_change: res.cash_change,
        });
        if (res.order_status === 'closed') {
          this.activeOrder.set(null);
          this.selectedTable.set(null);
        } else {
          this.activeOrder.set(res.order);
        }
        this.refreshTables();
        this.refreshMenu();
      },
      error: (e) => {
        this.errorMsg.set(String(e?.error?.detail ?? 'Error'));
        this.busy.set(false);
      },
    });
  }

  retailQuickCheckout(): void {
    const sh = this.activeShift();
    if (!sh || this.draftLines().length === 0) return;
    this.busy.set(true);
    const total = this.combinedTotal();
    this.posApi
      .createSale({
        shift_id: sh.id,
        lines: this.draftLines().map((d) => ({ variant_id: d.item.variant_id, qty: String(d.qty) })),
        idempotency_key: makeKey('rsale'),
      })
      .subscribe({
        next: (sale) => {
          this.posApi
            .addPayment(sale.id, {
              method: 'cash',
              amount: total,
              tendered_amount: total,
              auto_complete: true,
              idempotency_key: makeKey('rpay'),
            })
            .subscribe({
              next: (done) => {
                const finish = (finalSale: typeof done) => {
                  this.draftLines.set([]);
                  this.busy.set(false);
                  this.lastReceipt.set({
                    sale_number: finalSale.number,
                    queue_number: 0,
                    total_amount: finalSale.total_amount,
                    cash_change: finalSale.cash_change,
                  });
                  this.refreshMenu();
                };
                if (done.status === 'completed') {
                  finish(done);
                } else {
                  this.posApi.completeSale(done.id, makeKey('rcmp')).subscribe({
                    next: finish,
                    error: (e) => {
                      this.errorMsg.set(String(e?.error?.detail ?? 'Error'));
                      this.busy.set(false);
                    },
                  });
                }
              },
              error: (e) => {
                this.errorMsg.set(String(e?.error?.detail ?? 'Error'));
                this.busy.set(false);
              },
            });
        },
        error: (e) => {
          this.errorMsg.set(String(e?.error?.detail ?? 'Error'));
          this.busy.set(false);
        },
      });
  }

  requestVoidLine(lineId: string, status: string): void {
    const ord = this.activeOrder();
    if (!ord) return;
    if (status === 'draft' || status === 'queued') {
      this.restApi.voidLine(ord.id, lineId, { reason: 'Cancelled before prep' }).subscribe({
        next: (updated) => this.activeOrder.set(updated),
        error: (e) => this.errorMsg.set(String(e?.error?.detail ?? 'Error')),
      });
    } else {
      this.voidTarget.set({ lineId, status });
      this.voidError.set('');
    }
  }

  submitManagerVoid(ev: { pin: string; reason: string }): void {
    const ord = this.activeOrder();
    const vt = this.voidTarget();
    if (!ord || !vt) return;
    this.restApi.managerOverride({ branch_id: this.branchId(), pin: ev.pin, action: 'void_after_prep' }).subscribe({
      next: (ov) => {
        this.restApi.voidLine(ord.id, vt.lineId, {
          reason: ev.reason || 'Void after prep',
          manager_override_token: ov.override_token,
        }).subscribe({
          next: (updated) => {
            this.activeOrder.set(updated);
            this.voidTarget.set(null);
            this.voidError.set('');
          },
          error: (e) => this.voidError.set(String(e?.error?.detail ?? 'Error')),
        });
      },
      error: (e) => this.voidError.set(String(e?.error?.detail ?? 'Invalid PIN')),
    });
  }

  applyVoiceOrder(res: VoiceOrderResponse): void {
    this.voiceOpen.set(false);
    this.orderType.set(res.order_type);
    if (res.table_id) {
      const tbl = this.zones().flatMap((z) => z.tables).find((t) => t.id === res.table_id);
      if (tbl) this.selectedTable.set(tbl);
    }
    for (const ln of res.lines) {
      const match = this.menuItems().find((m) => m.variant_id === ln.variant_id);
      if (match) {
        this.pushDraftLine(
          match,
          Math.max(1, Math.round(Number(ln.qty))),
          ln.modifier_ids,
          ln.modifier_names,
          ln.unit_price,
          1,
          1,
          ''
        );
      }
    }
    this.workMode.set('counter');
    this.mobileTab.set('cart');
  }

  pairCurrentBrowser(): void {
    const bid = this.branchId();
    if (!bid) return;
    this.restApi.pairDevice({
      branch_id: bid,
      device_name: window.innerWidth < 768 ? 'Waiter Phone PWA' : 'Counter Terminal PWA',
      device_kind: window.innerWidth < 768 ? 'waiter_phone' : 'counter_pos',
    }).subscribe({
      next: (res) => {
        this.restApi.saveDeviceBinding(res.device_token, res.branch_id, res.branch_name);
        this.readyToast.set('Устройство привязано — теперь доступен PIN-вход!');
      },
      error: (e) => this.errorMsg.set(String(e?.error?.detail ?? 'Error')),
    });
  }

  lockTerminal(): void {
    const dt = this.restApi.getDeviceToken();
    this.restApi.deviceToken.set(dt);
    if (!dt) {
      void this.router.navigate(['/login']);
      return;
    }
    this.pinInput.set('');
    this.pinError.set('');
    this.locked.set(true);
  }

  onPinKey(k: string): void {
    this.pinError.set('');
    if (k === 'C') {
      this.pinInput.set('');
      return;
    }
    if (k === 'OK') {
      if (this.pinInput().length < 4) return;
      const dt = this.restApi.getDeviceToken();
      if (!dt) {
        this.pinError.set('Device not paired');
        return;
      }
      this.restApi.pinSwitch(dt, this.pinInput()).subscribe({
        next: (res) => {
          localStorage.setItem('mise_access_token', res.access);
          localStorage.setItem('mise_refresh_token', res.refresh);
          localStorage.setItem('mise_user', JSON.stringify(res.user));
          localStorage.setItem('mise_company_id', res.company_id);
          localStorage.setItem('mise_branch_id', res.branch_id);
          this.auth.accessToken.set(res.access);
          this.auth.refreshToken.set(res.refresh);
          this.auth.currentUser.set(res.user);
          this.auth.sessionVersion.update((v) => v + 1);
          this.tenant.selectedCompanyId.set(res.company_id);
          this.tenant.selectedBranchId.set(res.branch_id);
          this.locked.set(false);
          this.pinInput.set('');
          this.tenant.loadContext().subscribe({
            next: () => this.bootstrapBranch(),
            error: () => this.bootstrapBranch(),
          });
        },
        error: (e) => {
          this.pinError.set(String(e?.error?.detail ?? 'Invalid PIN'));
          this.pinInput.set('');
        },
      });
      return;
    }
    if (this.pinInput().length < 6) {
      this.pinInput.update((v) => v + k);
    }
  }

  hasPositiveAmount(v: string): boolean {
    return parseCents(v) > 0n;
  }

  isZeroAmount(v: string): boolean {
    return parseCents(v) === 0n;
  }

  stripQty(q: string): string {
    return q.includes('.') ? q.replace(/0+$/, '').replace(/\.$/, '') : q;
  }

  modLabels(mods: { name: string }[]): string {
    return mods.map((m) => m.name).join(', ');
  }
}
