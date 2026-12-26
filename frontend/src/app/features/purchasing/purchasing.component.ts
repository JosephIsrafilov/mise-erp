import { Component, HostListener, OnDestroy, effect, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { ActivatedRoute, Router } from '@angular/router';
import { LucideMail, LucidePhone, LucidePlus, LucideSearch, LucideTriangleAlert, LucideX } from '@lucide/angular';
import { TranslatePipe } from '@ngx-translate/core';
import { Observable, catchError, of } from 'rxjs';

import { ErpApiService } from '../../core/erp-api.service';
import { PriceHistoryItem, PurchaseOrder, Supplier } from '../../core/erp.models';
import { formatMoney, formatQty, formatShortDate, parseApiError } from '../../core/format';
import { I18nService } from '../../core/i18n.service';
import { RestaurantApiService } from '../../core/restaurant-api.service';
import { ScanInvoiceResponse } from '../../core/restaurant.models';
import { TenantService } from '../../core/tenant.service';
import { VariantOption } from '../../core/variant-picker.logic';
import { VariantPickerComponent } from '../../shared/variant-picker.component';

type PurchTab = 'suppliers' | 'orders' | 'history';

@Component({
  selector: 'mise-purchasing',
  standalone: true,
  imports: [
    FormsModule,
    TranslatePipe,
    LucidePlus,
    LucideSearch,
    LucideX,
    LucideMail,
    LucidePhone,
    LucideTriangleAlert,
    VariantPickerComponent,
  ],
  template: `
    <div class="erp-page fade-in">
      <div class="erp-header">
        <div>
          @switch (tab()) {
            @case ('suppliers') { <h1>{{ 'PURCH.SUPPLIERS_TITLE' | translate }}</h1><p>{{ 'PURCH.SUPPLIERS_SUBTITLE' | translate }}</p> }
            @case ('orders') { <h1>{{ 'PURCH.ORDERS_TITLE' | translate }}</h1><p>{{ 'PURCH.ORDERS_SUBTITLE' | translate }}</p> }
            @case ('history') { <h1>{{ 'PURCH.HISTORY_TITLE' | translate }}</h1><p>{{ 'PURCH.HISTORY_SUBTITLE' | translate }}</p> }
          }
        </div>
        @if (tenant.hasPermission('purchasing.manage') && (tab() === 'suppliers' || tab() === 'orders')) {
          <div style="display:flex;gap:8px;flex-wrap:wrap">
            @if (tab() === 'orders') {
              <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="openInvoiceScan()" data-testid="purch-scan-invoice-btn">
                📷 {{ 'AI.SCAN_INVOICE_BTN' | translate }}
              </button>
            }
            <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" (click)="openCreate()" data-testid="purch-create-btn">
              <svg lucidePlus [size]="16"></svg>
              {{ (tab() === 'suppliers' ? 'PURCH.NEW_SUPPLIER' : 'PURCH.NEW_ORDER') | translate }}
            </button>
          </div>
        }
      </div>

      @if (toastMsg()) { <div class="mise-alert mise-alert-success" role="status">{{ toastMsg() }}</div> }
      @if (errorMsg()) {
        <div class="mise-alert mise-alert-danger" role="alert">
          <div class="mise-alert-body">
            <svg lucideTriangleAlert [size]="16" style="flex-shrink:0;margin-top:1px"></svg>
            <span>{{ errorMsg() }}</span>
          </div>
          <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="reload()">{{ 'COMMON.RETRY' | translate }}</button>
        </div>
      }

      <section class="erp-panel">
        @if (scanOpen()) {
          <div class="erp-drawer-backdrop" (click)="scanOpen.set(false)" style="position:fixed;inset:0;background:rgba(15,23,42,0.45);z-index:60"></div>
          <div class="erp-panel" style="position:fixed;left:50%;top:50%;transform:translate(-50%,-50%);width:min(560px,calc(100vw - 24px));max-height:86vh;overflow-y:auto;padding:20px;z-index:61;display:flex;flex-direction:column;gap:12px" data-testid="scan-invoice-modal">
            <div style="display:flex;justify-content:space-between;align-items:center">
              <div>
                <h2 style="margin:0;font-size:17px">📷 {{ 'AI.SCAN_INVOICE_TITLE' | translate }}</h2>
                <span class="mise-badge mise-badge-warm">{{ 'AI.STUB_BADGE' | translate }}</span>
              </div>
              <button type="button" class="mise-btn mise-btn-ghost erp-btn-sm" (click)="scanOpen.set(false)">✕</button>
            </div>
            <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" [disabled]="scanBusy()" (click)="runInvoiceScan()" data-testid="run-scan-invoice-btn">
              {{ scanBusy() ? ('COMMON.LOADING' | translate) : ('AI.SCAN_RUN_DEMO' | translate) }}
            </button>
            @if (scanResult(); as sr) {
              @if (sr.price_alerts.length > 0) {
                <div class="mise-alert mise-alert-warning" data-testid="scan-price-alert">
                  ⚠ {{ sr.price_alerts[0].product_name }}: {{ sr.price_alerts[0].previous_price }} → {{ sr.price_alerts[0].scanned_price }} ₼ (+{{ sr.price_alerts[0].spike_percent }}%)
                </div>
              }
              <div class="mise-table-wrap">
                <table class="erp-table">
                  <thead><tr><th>Товар</th><th class="num">Кол-во</th><th class="num">Цена</th></tr></thead>
                  <tbody>
                    @for (ln of sr.lines; track ln.variant_id) {
                      <tr>
                        <td><strong>{{ ln.product_name }}</strong> <span class="mono text-muted">{{ ln.sku }}</span></td>
                        <td class="num">{{ ln.qty }} {{ ln.uom_symbol }}</td>
                        <td class="num">{{ ln.unit_cost }} ₼ @if (ln.price_spike_percent) { <span class="mise-badge mise-badge-danger">+{{ ln.price_spike_percent }}%</span> }</td>
                      </tr>
                    }
                  </tbody>
                </table>
              </div>
              <button type="button" class="mise-btn mise-btn-primary" [disabled]="submitting() || !sr.supplier_id" (click)="applyScanAsPo()" data-testid="apply-scan-po-btn">
                {{ 'AI.SCAN_CREATE_PO' | translate }}
              </button>
            }
          </div>
        }
        @switch (tab()) {
          @case ('suppliers') {
            <div class="erp-toolbar">
              <div class="erp-filters">
                <div class="erp-search">
                  <svg lucideSearch [size]="15"></svg>
                  <input class="mise-input" [placeholder]="'PURCH.SEARCH_SUPPLIER' | translate" [(ngModel)]="search" (keyup.enter)="reload()" />
                </div>
              </div>
              <span class="tabular text-muted">{{ suppliers().length }}</span>
            </div>

            @if (suppliers().length === 0) {
              <div class="erp-empty"><p>{{ (search ? 'INV.EMPTY_SEARCH' : 'INV.EMPTY_ROWS') | translate }}</p></div>
            } @else {
              <div class="desktop-only-table mise-table-wrap">
                <table class="erp-table" data-testid="suppliers-table">
                  <thead>
                    <tr>
                      <th>{{ 'PURCH.COL_SUPPLIER' | translate }}</th>
                      <th>{{ 'PURCH.COL_CONTACTS' | translate }}</th>
                      <th class="num">{{ 'PURCH.COL_TERMS' | translate }}</th>
                      <th class="num">{{ 'PURCH.COL_ORDERS' | translate }}</th>
                      <th class="num">{{ 'PURCH.COL_RECEIPTS' | translate }}</th>
                    </tr>
                  </thead>
                  <tbody>
                    @for (s of suppliers(); track s.id) {
                      <tr class="clickable row-tall" (click)="openSupplier(s)" [attr.data-testid]="'supplier-row-' + s.code">
                        <td><strong>{{ s.name }}</strong><span class="sub mono">{{ s.code }}</span></td>
                        <td>{{ s.email || '—' }}<span class="sub tabular">{{ s.phone || '' }}</span></td>
                        <td class="num">{{ s.payment_terms_days }}</td>
                        <td class="num">{{ s.orders_count }}</td>
                        <td class="num">{{ s.receipts_count }}</td>
                      </tr>
                    }
                  </tbody>
                </table>
              </div>

              <div class="mobile-card-list" data-testid="suppliers-mobile-list">
                @for (s of suppliers(); track s.id) {
                  <div class="m-card clickable" (click)="openSupplier(s)">
                    <div class="m-card-top">
                      <div>
                        <div class="m-card-title">{{ s.name }}</div>
                        <div class="m-card-sub mono">{{ s.code }}</div>
                      </div>
                      <span class="mise-badge mise-badge-neutral tabular">{{ s.orders_count }}</span>
                    </div>
                    <div class="m-card-meta">
                      <span>{{ s.phone || s.email || '—' }}</span>
                      <span class="tabular">{{ 'PURCH.COL_TERMS' | translate }}: {{ s.payment_terms_days }}</span>
                    </div>
                  </div>
                }
              </div>
            }
          }

          @case ('orders') {
            @if (filterSupplierId()) {
              <div class="erp-toolbar">
                <span><strong>{{ 'PURCH.FILTERED_BY_SUPPLIER' | translate }}:</strong> {{ activeSupplierName() }}</span>
                <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="clearSupplierFilter()">
                  {{ 'PURCH.CLEAR_SUPPLIER_FILTER' | translate }}
                </button>
              </div>
            }

            @if (orders().length === 0) {
              <div class="erp-empty"><p>{{ 'INV.EMPTY_ROWS' | translate }}</p></div>
            } @else {
              <div class="desktop-only-table mise-table-wrap">
                <table class="erp-table" data-testid="orders-table">
                  <thead>
                    <tr>
                      <th>{{ 'INV.COL_DOC' | translate }}</th>
                      <th>{{ 'PURCH.COL_SUPPLIER' | translate }}</th>
                      <th>{{ 'INV.COL_WAREHOUSE' | translate }}</th>
                      <th>{{ 'COMMON.STATUS' | translate }}</th>
                      <th class="num">{{ 'PURCH.COL_ORDERED' | translate }} / {{ 'PURCH.COL_RECEIVED' | translate }}</th>
                      @if (canViewCost()) { <th class="num">{{ 'PURCH.COL_TOTAL' | translate }}</th> }
                      <th>{{ 'COMMON.ACTIONS' | translate }}</th>
                    </tr>
                  </thead>
                  <tbody>
                    @for (po of orders(); track po.id) {
                      <tr class="row-tall">
                        <td><strong class="mono">{{ po.number }}</strong><span class="sub tabular">{{ shortDate(po.created_at) }}</span></td>
                        <td>{{ po.supplier_name }}</td>
                        <td>{{ po.warehouse_name }}</td>
                        <td>
                          <span class="mise-badge"
                            [class.mise-badge-teal]="po.status === 'received'"
                            [class.mise-badge-warm]="po.status === 'partially_received'"
                            [class.mise-badge-info]="po.status === 'ordered'"
                            [class.mise-badge-neutral]="po.status === 'draft' || po.status === 'cancelled'">
                            {{ 'STATUS.' + po.status | translate }}
                          </span>
                        </td>
                        <td class="num">{{ poProgress(po) }}</td>
                        @if (canViewCost()) { <td class="num">{{ money(po.subtotal_amount) }}</td> }
                        <td>
                          @if (po.status !== 'received' && po.status !== 'cancelled' && tenant.hasPermission('purchasing.manage')) {
                            <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" (click)="openReceive(po)">{{ 'PURCH.RECEIVE_PO' | translate }}</button>
                          }
                        </td>
                      </tr>
                    }
                  </tbody>
                </table>
              </div>

              <div class="mobile-card-list" data-testid="orders-mobile-list">
                @for (po of orders(); track po.id) {
                  <div class="m-card" (click)="togglePo(po.id)">
                    <div class="m-card-top">
                      <div>
                        <div class="m-card-title mono">{{ po.number }}</div>
                        <div class="m-card-sub">{{ po.supplier_name }} · {{ shortDate(po.created_at) }}</div>
                      </div>
                      @if (canViewCost()) {
                        <span class="m-card-price">{{ money(po.subtotal_amount) }}</span>
                      }
                    </div>
                    <div class="m-card-meta">
                      <span class="mise-badge"
                        [class.mise-badge-teal]="po.status === 'received'"
                        [class.mise-badge-warm]="po.status === 'partially_received'"
                        [class.mise-badge-info]="po.status === 'ordered'"
                        [class.mise-badge-neutral]="po.status === 'draft' || po.status === 'cancelled'">
                        {{ 'STATUS.' + po.status | translate }}
                      </span>
                      <span class="tabular">{{ poProgress(po) }}</span>
                    </div>
                    @if (expandedPoId() === po.id) {
                      <div class="m-card-details" (click)="$event.stopPropagation()">
                        <div><span class="m-detail-k">{{ 'INV.COL_WAREHOUSE' | translate }}</span><span class="m-detail-v">{{ po.warehouse_name }}</span></div>
                        @if (po.status !== 'received' && po.status !== 'cancelled' && tenant.hasPermission('purchasing.manage')) {
                          <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" (click)="openReceive(po)">{{ 'PURCH.RECEIVE_PO' | translate }}</button>
                        }
                      </div>
                    }
                  </div>
                }
              </div>
            }
          }

          @case ('history') {
            @if (!canViewCost()) {
              <div class="erp-empty"><p>{{ 'COMMON.NO_ACCESS' | translate }}</p></div>
            } @else if (history().length === 0) {
              <div class="erp-empty"><p>{{ 'INV.EMPTY_ROWS' | translate }}</p></div>
            } @else {
              <div class="desktop-only-table mise-table-wrap">
                <table class="erp-table" data-testid="price-history-table">
                  <thead>
                    <tr>
                      <th>{{ 'COMMON.DATE' | translate }}</th>
                      <th>{{ 'INV.COL_DOC' | translate }}</th>
                      <th>{{ 'PURCH.COL_SUPPLIER' | translate }}</th>
                      <th>{{ 'CATALOG.COL_PRODUCT' | translate }}</th>
                      <th class="num">{{ 'COMMON.QTY' | translate }}</th>
                      <th class="num">{{ 'PURCH.COL_UNIT_COST' | translate }}</th>
                      <th class="num">{{ 'PURCH.COL_TOTAL' | translate }}</th>
                    </tr>
                  </thead>
                  <tbody>
                    @for (h of history(); track h.id) {
                      <tr class="row-tall">
                        <td class="num text-muted">{{ shortDate(h.received_at) }}</td>
                        <td><span class="mono">{{ h.receipt_number }}</span><span class="sub mono">{{ h.batch_number }}</span></td>
                        <td>{{ h.supplier_name }}</td>
                        <td><strong>{{ h.product_name }}</strong><span class="sub mono">{{ h.variant_sku }}</span></td>
                        <td class="num">{{ qty(h.qty) }}</td>
                        <td class="num"><strong>{{ money(h.unit_cost) }}</strong></td>
                        <td class="num text-muted">{{ money(h.line_total) }}</td>
                      </tr>
                    }
                  </tbody>
                </table>
              </div>

              <div class="mobile-card-list">
                @for (h of history(); track h.id) {
                  <div class="m-card">
                    <div class="m-card-top">
                      <div>
                        <div class="m-card-title">{{ h.product_name }}</div>
                        <div class="m-card-sub">{{ h.supplier_name }} · {{ shortDate(h.received_at) }}</div>
                      </div>
                      <span class="m-card-price">{{ money(h.unit_cost) }}</span>
                    </div>
                    <div class="m-card-meta">
                      <span class="mono">{{ h.receipt_number }}</span>
                      <span class="tabular">{{ qty(h.qty) }} · {{ money(h.line_total) }}</span>
                    </div>
                  </div>
                }
              </div>
            }
          }
        }
      </section>
    </div>

    <!-- Supplier Detail Drawer (contacts + link to filtered orders only, zero fake debt/history) -->
    @if (selectedSupplier(); as sup) {
      <div class="erp-drawer-backdrop" (click)="selectedSupplier.set(null)">
        <div class="erp-drawer" role="dialog" aria-modal="true" data-testid="supplier-drawer" (click)="$event.stopPropagation()">
          <div class="erp-drawer-head">
            <h2>{{ 'PURCH.SUPPLIER_CARD' | translate }}</h2>
            <button type="button" class="mise-btn mise-btn-ghost erp-btn-sm" [attr.aria-label]="'COMMON.CLOSE' | translate" (click)="selectedSupplier.set(null)">
              <svg lucideX [size]="18"></svg>
            </button>
          </div>
          <div class="erp-drawer-body">
            <div>
              <h3 style="font-size:18px;margin-bottom:4px">{{ sup.name }}</h3>
              <span class="mise-badge mise-badge-neutral mono">{{ sup.code }}</span>
            </div>
            <div class="sup-meta-card">
              @if (sup.email) {
                <div class="sup-row"><svg lucideMail [size]="15"></svg><span>{{ sup.email }}</span></div>
              }
              @if (sup.phone) {
                <div class="sup-row"><svg lucidePhone [size]="15"></svg><span class="tabular">{{ sup.phone }}</span></div>
              }
              @if (sup.address) {
                <div class="sup-row"><span>{{ sup.address }}</span></div>
              }
              <div class="sup-row">
                <span class="text-muted">{{ 'PURCH.COL_TERMS' | translate }}:</span>
                <strong class="tabular">{{ sup.payment_terms_days }}</strong>
              </div>
            </div>

            <div>
              <h3 style="margin-bottom:8px">{{ 'PURCH.SUPPLIER_CONTACTS' | translate }}</h3>
              @if (sup.contacts.length) {
                <div class="contact-list">
                  @for (c of sup.contacts; track c.id) {
                    <div class="contact-card">
                      <strong>{{ c.full_name }}</strong>
                      @if (c.role_title) { <span class="text-muted"> · {{ c.role_title }}</span> }
                      <div class="c-sub">{{ c.phone || c.email || '—' }}</div>
                    </div>
                  }
                </div>
              } @else {
                <p class="text-muted" style="margin:0">{{ 'PURCH.SUPPLIER_NO_CONTACTS' | translate }}</p>
              }
            </div>
          </div>
          <div class="erp-drawer-foot">
            <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="selectedSupplier.set(null)">{{ 'COMMON.CLOSE' | translate }}</button>
            <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" (click)="viewSupplierOrders(sup)" data-testid="supplier-view-orders-btn">
              {{ 'PURCH.SUPPLIER_VIEW_ORDERS' | translate }} ({{ sup.orders_count }})
            </button>
          </div>
        </div>
      </div>
    }

    @if (drawerOpen()) {
      <div class="erp-drawer-backdrop" (click)="drawerOpen.set(false)">
        <div class="erp-drawer" role="dialog" aria-modal="true" (click)="$event.stopPropagation()">
          <div class="erp-drawer-head">
            <h2>{{ (tab() === 'suppliers' ? 'PURCH.NEW_SUPPLIER' : 'PURCH.NEW_ORDER') | translate }}</h2>
            <button type="button" class="mise-btn mise-btn-ghost erp-btn-sm" [attr.aria-label]="'COMMON.CLOSE' | translate" (click)="drawerOpen.set(false)"><svg lucideX [size]="18"></svg></button>
          </div>
          <div class="erp-drawer-body">
            @if (drawerError()) {
              <div class="mise-alert mise-alert-danger" role="alert">{{ drawerError() }}</div>
            }
            @if (tab() === 'suppliers') {
              <div class="erp-form-grid">
                <div><label class="mise-label" for="sup-code">{{ 'COMMON.CODE' | translate }}</label><input id="sup-code" class="mise-input mono" [(ngModel)]="supForm.code" /></div>
                <div><label class="mise-label" for="sup-name">{{ 'CATALOG.FIELD_NAME' | translate }}</label><input id="sup-name" class="mise-input" [(ngModel)]="supForm.name" /></div>
                <div><label class="mise-label" for="sup-email">{{ 'PURCH.FIELD_EMAIL' | translate }}</label><input id="sup-email" class="mise-input" [(ngModel)]="supForm.email" /></div>
                <div><label class="mise-label" for="sup-phone">{{ 'PURCH.FIELD_PHONE' | translate }}</label><input id="sup-phone" class="mise-input" [(ngModel)]="supForm.phone" /></div>
                <div><label class="mise-label" for="sup-terms">{{ 'PURCH.COL_TERMS' | translate }}</label><input id="sup-terms" type="number" class="mise-input tabular" [(ngModel)]="supForm.payment_terms_days" /></div>
              </div>
            } @else if (tab() === 'orders') {
              <div class="erp-form-grid">
                <div>
                  <label class="mise-label" for="po-sup">{{ 'PURCH.COL_SUPPLIER' | translate }}</label>
                  <select id="po-sup" class="mise-select" [(ngModel)]="poForm.supplier">
                    @for (s of suppliers(); track s.id) { <option [value]="s.id">{{ s.name }}</option> }
                  </select>
                </div>
                <div>
                  <label class="mise-label" for="po-wh">{{ 'PURCH.FIELD_WAREHOUSE' | translate }}</label>
                  <select id="po-wh" class="mise-select" [(ngModel)]="poForm.warehouse">
                    @for (w of tenant.activeBranch()?.warehouses || []; track w.id) { <option [value]="w.id">{{ w.name }}</option> }
                  </select>
                </div>
                <div class="full">
                  <label class="mise-label" for="po-var">{{ 'INV.FIELD_VARIANT' | translate }}</label>
                  <mise-variant-picker
                    inputId="po-var"
                    [companyId]="tenant.activeCompany()?.id || ''"
                    [branchId]="tenant.activeBranch()?.id || ''"
                    [warehouseId]="poForm.warehouse"
                    [showStock]="true"
                    [selectedOption]="poSelectedVariant()"
                    (variantSelected)="poSelectedVariant.set($event)"
                  />
                </div>
                <div><label class="mise-label" for="po-qty">{{ 'PURCH.COL_ORDERED' | translate }}</label><input id="po-qty" type="text" inputmode="decimal" class="mise-input tabular" [(ngModel)]="poForm.ordered_qty" /></div>
                <div><label class="mise-label" for="po-price">{{ 'PURCH.COL_UNIT_COST' | translate }} (AZN)</label><input id="po-price" type="text" inputmode="decimal" class="mise-input tabular" [(ngModel)]="poForm.unit_price" /></div>
              </div>
            }
          </div>
          <div class="erp-drawer-foot">
            <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="drawerOpen.set(false)">{{ 'COMMON.CANCEL' | translate }}</button>
            <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" [disabled]="submitting()" (click)="save()">{{ 'COMMON.SAVE' | translate }}</button>
          </div>
        </div>
      </div>
    }

    @if (receivingPo(); as po) {
      <div class="erp-drawer-backdrop" (click)="receivingPo.set(null)">
        <div class="erp-drawer" role="dialog" aria-modal="true" (click)="$event.stopPropagation()">
          <div class="erp-drawer-head">
            <h2>{{ 'PURCH.RECEIVE_PO' | translate }} — {{ po.number }}</h2>
            <button type="button" class="mise-btn mise-btn-ghost erp-btn-sm" [attr.aria-label]="'COMMON.CLOSE' | translate" (click)="receivingPo.set(null)"><svg lucideX [size]="18"></svg></button>
          </div>
          <div class="erp-drawer-body">
            @if (drawerError()) { <div class="mise-alert mise-alert-danger" role="alert">{{ drawerError() }}</div> }
            <p class="text-muted" style="margin:0">{{ 'PURCH.PARTIAL_NOTE' | translate }}</p>
            @for (line of receiveDraft; track line.pol_id) {
              <div class="rec-row">
                <div><strong>{{ line.sku }}</strong><span class="sub tabular">{{ 'PURCH.COL_REMAINING' | translate }}: {{ qty(line.remaining) }}</span></div>
                <input type="text" inputmode="decimal" class="erp-input-sm tabular" style="width:96px" [(ngModel)]="line.qty" />
              </div>
            }
          </div>
          <div class="erp-drawer-foot">
            <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="receivingPo.set(null)">{{ 'COMMON.CANCEL' | translate }}</button>
            <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" [disabled]="submitting()" (click)="submitReceive(po)">{{ 'INV.ACTION_POST' | translate }}</button>
          </div>
        </div>
      </div>
    }
  `,
  styles: `
    .rec-row {
      display: flex;
      justify-content: space-between;
      align-items: center;
      padding: 10px 12px;
      border: 1px solid var(--border-subtle);
      border-radius: var(--radius-sm);
      background: var(--bg-canvas);
      gap: 12px;
    }
    .rec-row .sub { display: block; font-size: 12px; color: var(--text-secondary); }
    .sup-meta-card {
      padding: 12px 16px;
      border-radius: var(--radius-sm);
      background: var(--bg-canvas);
      border: 1px solid var(--border-subtle);
      display: flex;
      flex-direction: column;
      gap: 8px;
    }
    .sup-row { display: flex; align-items: center; gap: 8px; font-size: 14px; }
    .contact-list { display: flex; flex-direction: column; gap: 8px; }
    .contact-card { padding: 10px 12px; border: 1px solid var(--border-subtle); border-radius: var(--radius-sm); font-size: 13px; }
    .c-sub { margin-top: 2px; font-size: 12px; color: var(--text-secondary); }
  `,
})
export class PurchasingComponent implements OnDestroy {
  private readonly route = inject(ActivatedRoute);
  private readonly router = inject(Router);
  private readonly erp = inject(ErpApiService);
  private readonly restApi = inject(RestaurantApiService);
  readonly tenant = inject(TenantService);
  readonly i18n = inject(I18nService);

  readonly tab = signal<PurchTab>('suppliers');
  readonly drawerOpen = signal(false);
  readonly submitting = signal(false);
  readonly toastMsg = signal('');
  readonly errorMsg = signal('');
  readonly drawerError = signal('');

  readonly suppliers = signal<Supplier[]>([]);
  readonly orders = signal<PurchaseOrder[]>([]);
  readonly history = signal<PriceHistoryItem[]>([]);
  readonly receivingPo = signal<PurchaseOrder | null>(null);
  readonly selectedSupplier = signal<Supplier | null>(null);
  readonly filterSupplierId = signal('');
  readonly expandedPoId = signal<string | null>(null);
  readonly poSelectedVariant = signal<VariantOption | null>(null);
  readonly scanOpen = signal(false);
  readonly scanBusy = signal(false);
  readonly scanResult = signal<ScanInvoiceResponse | null>(null);

  search = '';
  supForm = { code: '', name: '', email: '', phone: '', payment_terms_days: 14 };
  poForm = { supplier: '', warehouse: '', ordered_qty: '10', unit_price: '0' };
  receiveDraft: Array<{ pol_id: string; variant: string; sku: string; remaining: string; qty: string; unit_cost: string }> = [];

  private reqSeq = 0;
  private readonly routeSub;
  private readonly qpSub;

  constructor() {
    this.routeSub = this.route.data.subscribe((d) => {
      this.tab.set((d['tab'] as PurchTab) || 'suppliers');
      this.drawerOpen.set(false);
      this.selectedSupplier.set(null);
      this.reload();
    });
    this.qpSub = this.route.queryParamMap.subscribe((qp) => {
      this.filterSupplierId.set(qp.get('supplier_id') || '');
      if (this.tenant.activeCompany()) this.reload();
    });
    effect(() => {
      const company = this.tenant.activeCompany();
      const version = this.tenant.scopeVersion();
      void version;
      if (!company) return;
      this.poForm.warehouse = this.tenant.activeBranch()?.warehouses[0]?.id ?? '';
      this.suppliers.set([]);
      this.orders.set([]);
      this.history.set([]);
      this.selectedSupplier.set(null);
      this.reload();
    });
  }

  ngOnDestroy(): void {
    this.routeSub.unsubscribe();
    this.qpSub.unsubscribe();
  }

  @HostListener('document:keydown.escape')
  onEsc(): void {
    if (this.selectedSupplier()) this.selectedSupplier.set(null);
    else if (this.receivingPo()) this.receivingPo.set(null);
    else if (this.drawerOpen()) this.drawerOpen.set(false);
  }

  canViewCost(): boolean {
    return this.tenant.hasPermission('finance.view_cost');
  }

  money(v: string | null | undefined): string {
    return formatMoney(v, this.i18n.currentLang());
  }

  qty(v: string | null | undefined): string {
    return formatQty(v, this.i18n.currentLang());
  }

  shortDate(iso: string | null | undefined): string {
    return formatShortDate(iso, this.i18n.currentLang());
  }

  activeSupplierName(): string {
    return this.suppliers().find((s) => s.id === this.filterSupplierId())?.name ?? '';
  }

  togglePo(id: string): void {
    this.expandedPoId.update((cur) => (cur === id ? null : id));
  }

  openSupplier(s: Supplier): void {
    this.selectedSupplier.set(s);
  }

  viewSupplierOrders(s: Supplier): void {
    this.selectedSupplier.set(null);
    void this.router.navigate(['/purchasing/orders'], { queryParams: { supplier_id: s.id } });
  }

  clearSupplierFilter(): void {
    void this.router.navigate(['/purchasing/orders']);
  }

  openCreate(): void {
    this.drawerError.set('');
    this.poSelectedVariant.set(null);
    this.drawerOpen.set(true);
  }

  reload(): void {
    const company = this.tenant.activeCompany();
    const branch = this.tenant.activeBranch();
    if (!company || !branch) return;
    const seq = ++this.reqSeq;
    this.errorMsg.set('');

    this.erp
      .getSuppliers(company.id, this.search)
      .pipe(catchError((err) => {
        if (seq === this.reqSeq) this.errorMsg.set(parseApiError(err, 'Ошибка загрузки поставщиков.', 'Нет связи с сервером.').message);
        return of(null);
      }))
      .subscribe((s) => {
        if (seq !== this.reqSeq || !s) return;
        this.suppliers.set(s);
        if (!this.poForm.supplier && s.length) this.poForm.supplier = s[0].id;
      });

    this.erp
      .getPurchaseOrders({
        company_id: company.id,
        branch_id: branch.id,
        supplier_id: this.filterSupplierId() || undefined,
      })
      .pipe(catchError(() => of(null)))
      .subscribe((r) => {
        if (seq === this.reqSeq && r) this.orders.set(r.results);
      });

    if (this.canViewCost()) {
      this.erp
        .getPriceHistory({ company_id: company.id })
        .pipe(catchError(() => of(null)))
        .subscribe((r) => {
          if (seq === this.reqSeq && r) this.history.set(r.results);
        });
    }
  }

  poProgress(po: PurchaseOrder): string {
    const ord = po.lines.reduce((acc, l) => acc + Number(l.ordered_qty), 0);
    const rec = po.lines.reduce((acc, l) => acc + Number(l.received_qty), 0);
    return `${formatQty(rec, this.i18n.currentLang())} / ${formatQty(ord, this.i18n.currentLang())}`;
  }

  openReceive(po: PurchaseOrder): void {
    this.drawerError.set('');
    this.receivingPo.set(po);
    this.receiveDraft = po.lines
      .filter((l) => Number(l.remaining_qty) > 0)
      .map((l) => ({
        pol_id: l.id,
        variant: l.variant,
        sku: l.variant_sku,
        remaining: l.remaining_qty,
        qty: String(Number(l.remaining_qty)),
        unit_cost: l.unit_price ?? '0',
      }));
  }

  submitReceive(po: PurchaseOrder): void {
    if (this.submitting()) return;
    const lines = this.receiveDraft
      .map((l) => ({ ...l, normQty: String(l.qty).trim().replace(',', '.') }))
      .filter((l) => Number(l.normQty) > 0)
      .map((l) => ({ purchase_order_line: l.pol_id, variant: l.variant, qty: l.normQty, unit_cost: l.unit_cost }));
    if (lines.length === 0) return;
    this.submitting.set(true);
    this.drawerError.set('');
    this.erp
      .createGoodsReceipt({
        warehouse: po.warehouse,
        supplier: po.supplier,
        purchase_order: po.id,
        post_immediately: true,
        lines,
      })
      .subscribe({
        next: () => {
          this.submitting.set(false);
          this.receivingPo.set(null);
          this.flash(this.i18n.currentLang() === 'en' ? 'Receipt posted.' : 'Приёмка проведена.');
          this.reload();
        },
        error: (e) => {
          this.submitting.set(false);
          this.drawerError.set(parseApiError(e, 'Ошибка приёмки.', 'Нет связи с сервером.').message);
        },
      });
  }

  save(): void {
    const company = this.tenant.activeCompany();
    if (!company || this.submitting()) return;
    this.drawerError.set('');

    let req: Observable<unknown>;
    if (this.tab() === 'suppliers') {
      req = this.erp.createSupplier({ company: company.id, ...this.supForm });
    } else {
      const v = this.poSelectedVariant();
      if (!v) {
        this.drawerError.set(this.i18n.currentLang() === 'en' ? 'Select a product and variant.' : 'Выберите товар и вариант из списка.');
        return;
      }
      req = this.erp.createPurchaseOrder({
        warehouse: this.poForm.warehouse,
        supplier: this.poForm.supplier,
        lines: [{
          variant: v.variantId,
          ordered_qty: String(this.poForm.ordered_qty).trim().replace(',', '.'),
          unit_price: String(this.poForm.unit_price).trim().replace(',', '.'),
        }],
      });
    }

    this.submitting.set(true);
    req.subscribe({
      next: () => {
        this.submitting.set(false);
        this.drawerOpen.set(false);
        this.flash(this.i18n.currentLang() === 'en' ? 'Saved.' : 'Сохранено.');
        this.reload();
      },
      error: (e) => {
        this.submitting.set(false);
        this.drawerError.set(parseApiError(e, 'Ошибка сохранения.', 'Нет связи с сервером.').message);
      },
    });
  }

  private flash(msg: string): void {
    this.toastMsg.set(msg);
    setTimeout(() => this.toastMsg.set(''), 3000);
  }

  openInvoiceScan(): void {
    this.scanOpen.set(true);
    this.scanResult.set(null);
  }

  runInvoiceScan(): void {
    const branch = this.tenant.activeBranch();
    if (!branch) return;
    this.scanBusy.set(true);
    this.restApi.scanInvoice({ branch_id: branch.id, filename: 'supplier_invoice_demo.jpg' }).subscribe({
      next: (res) => {
        this.scanResult.set(res);
        this.scanBusy.set(false);
      },
      error: (e) => {
        this.scanBusy.set(false);
        this.errorMsg.set(parseApiError(e, 'Ошибка сканирования.', 'Нет связи.').message);
      },
    });
  }

  applyScanAsPo(): void {
    const sr = this.scanResult();
    const whId = this.tenant.activeBranch()?.warehouses?.[0]?.id;
    if (!sr || !sr.supplier_id || !whId) return;
    this.submitting.set(true);
    this.erp
      .createPurchaseOrder({
        supplier: sr.supplier_id,
        warehouse: whId,
        notes: `AI Scan ${sr.invoice_number}`,
        lines: sr.lines.map((l) => ({
          variant: l.variant_id,
          ordered_qty: l.qty,
          unit_price: l.unit_cost,
        })),
      })
      .subscribe({
        next: (po) => {
          this.submitting.set(false);
          this.scanOpen.set(false);
          this.flash(`PO ${po.number} created from AI scan.`);
          this.reload();
        },
        error: (e) => {
          this.submitting.set(false);
          this.errorMsg.set(parseApiError(e, 'Ошибка создания заказа.', 'Нет связи.').message);
        },
      });
  }
}
