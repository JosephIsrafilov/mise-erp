import { Component, HostListener, OnDestroy, effect, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { ActivatedRoute, RouterLink } from '@angular/router';
import { LucidePlus, LucideSearch, LucideTriangleAlert, LucideX } from '@lucide/angular';
import { TranslatePipe, TranslateService } from '@ngx-translate/core';
import { Observable, catchError, of } from 'rxjs';

import { ErpApiService } from '../../core/erp-api.service';
import {
  GoodsReceipt,
  InventoryCount,
  InventoryCountSnapshot,
  StockAdjustment,
  StockMovement,
  StockTransfer,
} from '../../core/erp.models';
import {
  compareDecimal,
  formatDateTime,
  formatMoney,
  formatQty,
  formatShortDate,
  parseApiError,
} from '../../core/format';
import { I18nService } from '../../core/i18n.service';
import { TenantService } from '../../core/tenant.service';
import { VariantOption } from '../../core/variant-picker.logic';
import { ConfirmDialogComponent } from '../../shared/confirm-dialog.component';
import { VariantPickerComponent } from '../../shared/variant-picker.component';

type OpsTab = 'movements' | 'receipts' | 'transfers' | 'adjustments' | 'counts';

interface PendingConfirm {
  title: string;
  message: string;
  confirmLabel: string;
  danger: boolean;
  details: Array<{ label: string; value: string }>;
  run: () => Observable<unknown>;
  doneMsg: string;
}

@Component({
  selector: 'mise-inventory-ops',
  standalone: true,
  imports: [
    FormsModule,
    RouterLink,
    TranslatePipe,
    LucidePlus,
    LucideSearch,
    LucideX,
    LucideTriangleAlert,
    VariantPickerComponent,
    ConfirmDialogComponent,
  ],
  template: `
    <div class="erp-page fade-in">
      <div class="erp-header">
        <div>
          @switch (tab()) {
            @case ('movements') { <h1>{{ 'INV.MOVEMENTS_TITLE' | translate }}</h1><p>{{ 'INV.MOVEMENTS_SUBTITLE' | translate }}</p> }
            @case ('receipts') { <h1>{{ 'INV.RECEIPTS_TITLE' | translate }}</h1><p>{{ 'INV.RECEIPTS_SUBTITLE' | translate }}</p> }
            @case ('transfers') { <h1>{{ 'INV.TRANSFERS_TITLE' | translate }}</h1><p>{{ 'INV.TRANSFERS_SUBTITLE' | translate }}</p> }
            @case ('adjustments') { <h1>{{ 'INV.ADJUSTMENTS_TITLE' | translate }}</h1><p>{{ 'INV.ADJUSTMENTS_SUBTITLE' | translate }}</p> }
            @case ('counts') { <h1>{{ 'INV.COUNTS_TITLE' | translate }}</h1><p>{{ 'INV.COUNTS_SUBTITLE' | translate }}</p> }
          }
        </div>
        @if (tenant.hasPermission('inventory.manage') && (tab() === 'transfers' || tab() === 'adjustments' || tab() === 'counts')) {
          <button
            type="button"
            class="mise-btn mise-btn-primary erp-btn-sm"
            (click)="openDrawer()"
            data-testid="ops-create-btn"
          >
            <svg lucidePlus [size]="16"></svg>
            @switch (tab()) {
              @case ('transfers') { {{ 'INV.ACTION_NEW_TRANSFER' | translate }} }
              @case ('adjustments') { {{ 'INV.ACTION_NEW_ADJUSTMENT' | translate }} }
              @default { {{ 'INV.ACTION_NEW_COUNT' | translate }} }
            }
          </button>
        }
      </div>

      @if (toastMsg()) { <div class="mise-alert mise-alert-success" role="status" data-testid="ops-toast">{{ toastMsg() }}</div> }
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
        @switch (tab()) {
          @case ('movements') {
            <div class="erp-toolbar">
              <div class="erp-filters">
                <div class="erp-search">
                  <svg lucideSearch [size]="15"></svg>
                  <input class="mise-input" [placeholder]="'CATALOG.SEARCH_PLACEHOLDER' | translate" [(ngModel)]="search" (keyup.enter)="reload()" />
                </div>
                <select class="erp-select-sm" [(ngModel)]="movType" (change)="reload()">
                  <option value="">{{ 'INV.ALL_MOV_TYPES' | translate }}</option>
                  @for (mt of movTypes; track mt) {
                    <option [value]="mt">{{ 'MOV.' + mt | translate }}</option>
                  }
                </select>
              </div>
              <span class="text-muted tabular">{{ movements().length }}</span>
            </div>

            @if (movements().length === 0) {
              <div class="erp-empty"><p>{{ (search || movType ? 'INV.EMPTY_SEARCH' : 'INV.EMPTY_ROWS') | translate }}</p></div>
            } @else {
              <div class="desktop-only-table mise-table-wrap">
                <table class="erp-table" data-testid="movements-table">
                  <thead>
                    <tr>
                      <th>{{ 'COMMON.DATE' | translate }}</th>
                      <th>{{ 'CATALOG.COL_PRODUCT' | translate }}</th>
                      <th>{{ 'CATALOG.COL_TYPE' | translate }}</th>
                      <th>{{ 'INV.COL_WAREHOUSE' | translate }}</th>
                      <th>{{ 'INV.COL_BATCH' | translate }}</th>
                      <th class="num">{{ 'COMMON.QTY' | translate }}</th>
                      @if (canViewCost()) {
                        <th class="num">{{ 'INV.COL_AVG_COST' | translate }}</th>
                        <th class="num">{{ 'INV.COL_VALUE' | translate }}</th>
                      }
                    </tr>
                  </thead>
                  <tbody>
                    @for (m of movements(); track m.id) {
                      <tr class="row-tall">
                        <td class="num text-muted">{{ dateTime(m.posted_at) }}</td>
                        <td><strong>{{ m.product_name }}</strong><span class="sub mono">{{ m.variant_sku }}{{ m.reference_code ? ' · ' + m.reference_code : '' }}</span></td>
                        <td><span class="mise-badge" [class.mise-badge-teal]="m.direction === 'in'" [class.mise-badge-warm]="m.direction === 'out'">{{ 'MOV.' + m.movement_type | translate }}</span></td>
                        <td>{{ m.warehouse_name }} · {{ m.location_code }}</td>
                        <td class="mono text-muted">
                          @for (a of m.batch_allocations; track a.id) {
                            <div>{{ a.batch_number }} ({{ qty(a.qty) }})</div>
                          }
                        </td>
                        <td class="num"><strong>{{ m.direction === 'in' ? '+' : '−' }}{{ qty(m.qty) }}</strong></td>
                        @if (canViewCost()) {
                          <td class="num text-muted">{{ money(m.unit_cost) }}</td>
                          <td class="num">{{ money(m.total_cost) }}</td>
                        }
                      </tr>
                    }
                  </tbody>
                </table>
              </div>

              <div class="mobile-card-list">
                @for (m of movements(); track m.id) {
                  <div class="m-card">
                    <div class="m-card-top">
                      <div>
                        <div class="m-card-title">{{ m.product_name }}</div>
                        <div class="m-card-sub"><span class="mono">{{ m.variant_sku }}</span> · {{ m.warehouse_name }}</div>
                      </div>
                      <span class="m-card-price">{{ m.direction === 'in' ? '+' : '−' }}{{ qty(m.qty) }}</span>
                    </div>
                    <div class="m-card-meta">
                      <span class="mise-badge" [class.mise-badge-teal]="m.direction === 'in'" [class.mise-badge-warm]="m.direction === 'out'">{{ 'MOV.' + m.movement_type | translate }}</span>
                      <span class="tabular">{{ dateTime(m.posted_at) }}</span>
                    </div>
                  </div>
                }
              </div>
            }
          }

          @case ('receipts') {
            @if (receipts().length === 0) {
              <div class="erp-empty"><p>{{ 'INV.EMPTY_ROWS' | translate }}</p></div>
            } @else {
              <div class="desktop-only-table mise-table-wrap">
                <table class="erp-table" data-testid="receipts-table">
                  <thead>
                    <tr>
                      <th>{{ 'INV.COL_DOC' | translate }}</th>
                      <th>{{ 'PURCH.COL_SUPPLIER' | translate }}</th>
                      <th>{{ 'INV.COL_WAREHOUSE' | translate }}</th>
                      <th>PO</th>
                      <th>{{ 'COMMON.STATUS' | translate }}</th>
                      <th class="num">{{ 'COMMON.DATE' | translate }}</th>
                      @if (canViewCost()) { <th class="num">{{ 'PURCH.COL_TOTAL' | translate }}</th> }
                    </tr>
                  </thead>
                  <tbody>
                    @for (r of receipts(); track r.id) {
                      <tr>
                        <td class="mono"><strong>{{ r.number }}</strong></td>
                        <td>{{ r.supplier_name }}</td>
                        <td>{{ r.warehouse_name }} · {{ r.location_code }}</td>
                        <td class="mono text-muted">{{ r.po_number || '—' }}</td>
                        <td><span class="mise-badge" [class.mise-badge-teal]="r.status === 'posted'" [class.mise-badge-neutral]="r.status !== 'posted'">{{ 'STATUS.' + r.status | translate }}</span></td>
                        <td class="num text-muted">{{ shortDate(r.received_at) }}</td>
                        @if (canViewCost()) { <td class="num">{{ money(r.total_amount) }}</td> }
                      </tr>
                    }
                  </tbody>
                </table>
              </div>
              <div class="mobile-card-list">
                @for (r of receipts(); track r.id) {
                  <div class="m-card">
                    <div class="m-card-top">
                      <div>
                        <div class="m-card-title">{{ r.supplier_name }}</div>
                        <div class="m-card-sub"><span class="mono">{{ r.number }}</span> · {{ shortDate(r.received_at) }}</div>
                      </div>
                      @if (canViewCost()) { <span class="m-card-price">{{ money(r.total_amount) }}</span> }
                    </div>
                    <div class="m-card-meta">
                      <span>{{ r.warehouse_name }}</span>
                      <span class="mise-badge" [class.mise-badge-teal]="r.status === 'posted'" [class.mise-badge-neutral]="r.status !== 'posted'">{{ 'STATUS.' + r.status | translate }}</span>
                    </div>
                  </div>
                }
              </div>
            }
          }

          @case ('transfers') {
            @if (transfers().length === 0) {
              <div class="erp-empty"><p>{{ 'INV.EMPTY_ROWS' | translate }}</p></div>
            } @else {
              <div class="desktop-only-table mise-table-wrap">
                <table class="erp-table" data-testid="transfers-table">
                  <thead>
                    <tr>
                      <th>{{ 'INV.COL_DOC' | translate }}</th>
                      <th>{{ 'INV.COL_ROUTE' | translate }}</th>
                      <th>{{ 'COMMON.STATUS' | translate }}</th>
                      <th class="num">{{ 'COMMON.DATE' | translate }}</th>
                      <th>{{ 'COMMON.ACTIONS' | translate }}</th>
                    </tr>
                  </thead>
                  <tbody>
                    @for (t of transfers(); track t.id) {
                      <tr class="row-tall">
                        <td><strong class="mono">{{ t.number }}</strong><span class="sub">{{ t.notes }}</span></td>
                        <td>{{ t.source_warehouse_name }} → {{ t.dest_warehouse_name }}</td>
                        <td><span class="mise-badge" [class.mise-badge-teal]="t.status === 'posted'" [class.mise-badge-warm]="t.status === 'in_transit'" [class.mise-badge-neutral]="t.status === 'draft'">{{ 'STATUS.' + t.status | translate }}</span></td>
                        <td class="num text-muted">{{ shortDate(t.created_at) }}</td>
                        <td>
                          @if (t.status === 'draft' && tenant.hasPermission('inventory.manage')) {
                            <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" (click)="askPostTransfer(t)" [attr.data-testid]="'post-transfer-' + t.number">{{ 'INV.ACTION_POST' | translate }}</button>
                          }
                          @if (t.status === 'in_transit' && tenant.hasPermission('inventory.manage')) {
                            <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" (click)="askReceiveTransfer(t)">{{ 'INV.ACTION_RECEIVE_TRANSIT' | translate }}</button>
                          }
                        </td>
                      </tr>
                    }
                  </tbody>
                </table>
              </div>

              <div class="mobile-card-list">
                @for (t of transfers(); track t.id) {
                  <div class="m-card">
                    <div class="m-card-top">
                      <div>
                        <div class="m-card-title mono">{{ t.number }}</div>
                        <div class="m-card-sub">{{ t.source_warehouse_name }} → {{ t.dest_warehouse_name }}</div>
                      </div>
                      <span class="mise-badge" [class.mise-badge-teal]="t.status === 'posted'" [class.mise-badge-warm]="t.status === 'in_transit'" [class.mise-badge-neutral]="t.status === 'draft'">{{ 'STATUS.' + t.status | translate }}</span>
                    </div>
                    <div class="m-card-meta">
                      <span class="tabular">{{ shortDate(t.created_at) }}</span>
                      @if (t.status === 'draft' && tenant.hasPermission('inventory.manage')) {
                        <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" (click)="askPostTransfer(t)">{{ 'INV.ACTION_POST' | translate }}</button>
                      }
                      @if (t.status === 'in_transit' && tenant.hasPermission('inventory.manage')) {
                        <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" (click)="askReceiveTransfer(t)">{{ 'INV.ACTION_RECEIVE_TRANSIT' | translate }}</button>
                      }
                    </div>
                  </div>
                }
              </div>
            }
          }

          @case ('adjustments') {
            @if (adjustments().length === 0) {
              <div class="erp-empty"><p>{{ 'INV.EMPTY_ROWS' | translate }}</p></div>
            } @else {
              <div class="desktop-only-table mise-table-wrap">
                <table class="erp-table" data-testid="adjustments-table">
                  <thead>
                    <tr>
                      <th>{{ 'INV.COL_DOC' | translate }}</th>
                      <th>{{ 'INV.COL_REASON' | translate }}</th>
                      <th>{{ 'INV.COL_WAREHOUSE' | translate }}</th>
                      <th>{{ 'COMMON.STATUS' | translate }}</th>
                      @if (canViewCost()) { <th class="num">{{ 'INV.COL_VALUE' | translate }}</th> }
                      <th>{{ 'COMMON.ACTIONS' | translate }}</th>
                    </tr>
                  </thead>
                  <tbody>
                    @for (a of adjustments(); track a.id) {
                      <tr class="row-tall">
                        <td><strong class="mono">{{ a.number }}</strong><span class="sub">{{ a.notes }}</span></td>
                        <td><span class="mise-badge mise-badge-warm">{{ 'ADJ.' + a.reason | translate }}</span></td>
                        <td>{{ a.warehouse_name }} · {{ a.location_code }}</td>
                        <td><span class="mise-badge" [class.mise-badge-teal]="a.status === 'posted'" [class.mise-badge-neutral]="a.status === 'draft'">{{ 'STATUS.' + a.status | translate }}</span></td>
                        @if (canViewCost()) { <td class="num">{{ money(a.total_cost) }}</td> }
                        <td>
                          @if (a.status === 'draft' && tenant.hasPermission('inventory.manage')) {
                            <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" (click)="askPostAdjustment(a)">{{ 'INV.ACTION_POST' | translate }}</button>
                          }
                        </td>
                      </tr>
                    }
                  </tbody>
                </table>
              </div>

              <div class="mobile-card-list">
                @for (a of adjustments(); track a.id) {
                  <div class="m-card">
                    <div class="m-card-top">
                      <div>
                        <div class="m-card-title mono">{{ a.number }}</div>
                        <div class="m-card-sub">{{ a.warehouse_name }} · {{ 'ADJ.' + a.reason | translate }}</div>
                      </div>
                      <span class="mise-badge" [class.mise-badge-teal]="a.status === 'posted'" [class.mise-badge-neutral]="a.status === 'draft'">{{ 'STATUS.' + a.status | translate }}</span>
                    </div>
                    @if (a.status === 'draft' && tenant.hasPermission('inventory.manage')) {
                      <div class="m-card-meta">
                        <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" (click)="askPostAdjustment(a)">{{ 'INV.ACTION_POST' | translate }}</button>
                      </div>
                    }
                  </div>
                }
              </div>
            }
          }

          @case ('counts') {
            @if (counts().length === 0) {
              <div class="erp-empty"><p>{{ 'INV.EMPTY_ROWS' | translate }}</p></div>
            } @else {
              <div class="desktop-only-table mise-table-wrap">
                <table class="erp-table" data-testid="counts-table">
                  <thead>
                    <tr>
                      <th>{{ 'INV.COL_DOC' | translate }}</th>
                      <th>{{ 'INV.COL_WAREHOUSE' | translate }}</th>
                      <th>{{ 'COMMON.STATUS' | translate }}</th>
                      <th class="num">{{ 'INV.COL_SYS_QTY' | translate }} / {{ 'INV.COL_CNT_QTY' | translate }}</th>
                      <th class="num">{{ 'INV.COL_VAR_QTY' | translate }}</th>
                      <th>{{ 'COMMON.ACTIONS' | translate }}</th>
                    </tr>
                  </thead>
                  <tbody>
                    @for (c of counts(); track c.id) {
                      <tr class="row-tall">
                        <td><strong class="mono">{{ c.number }}</strong><span class="sub">{{ c.notes }}</span></td>
                        <td>{{ c.warehouse_name }} · {{ c.location_code }}</td>
                        <td><span class="mise-badge" [class.mise-badge-teal]="c.status === 'posted'" [class.mise-badge-neutral]="c.status === 'draft'">{{ 'STATUS.' + c.status | translate }}</span></td>
                        <td class="num">{{ qty(c.lines[0]?.system_qty || '0') }} / {{ qty(c.lines[0]?.counted_qty || '0') }}</td>
                        <td class="num">{{ qty(c.lines[0]?.variance_qty || '0') }}</td>
                        <td>
                          @if (c.status === 'draft' && tenant.hasPermission('inventory.manage')) {
                            <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" (click)="askPostCount(c)">{{ 'INV.ACTION_POST' | translate }}</button>
                          }
                        </td>
                      </tr>
                    }
                  </tbody>
                </table>
              </div>

              <div class="mobile-card-list">
                @for (c of counts(); track c.id) {
                  <div class="m-card">
                    <div class="m-card-top">
                      <div>
                        <div class="m-card-title mono">{{ c.number }}</div>
                        <div class="m-card-sub">{{ c.warehouse_name }} · {{ qty(c.lines[0]?.system_qty || '0') }} / {{ qty(c.lines[0]?.counted_qty || '0') }}</div>
                      </div>
                      <span class="mise-badge" [class.mise-badge-teal]="c.status === 'posted'" [class.mise-badge-neutral]="c.status === 'draft'">{{ 'STATUS.' + c.status | translate }}</span>
                    </div>
                    @if (c.status === 'draft' && tenant.hasPermission('inventory.manage')) {
                      <div class="m-card-meta">
                        <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" (click)="askPostCount(c)">{{ 'INV.ACTION_POST' | translate }}</button>
                      </div>
                    }
                  </div>
                }
              </div>
            }
          }
        }
      </section>
    </div>

    @if (drawerOpen()) {
      <div class="erp-drawer-backdrop" (click)="closeDrawer()">
        <div
          class="erp-drawer"
          role="dialog"
          aria-modal="true"
          data-testid="ops-drawer"
          (click)="$event.stopPropagation()"
        >
          <div class="erp-drawer-head">
            <h2>
              @switch (tab()) {
                @case ('transfers') { {{ 'INV.ACTION_NEW_TRANSFER' | translate }} }
                @case ('adjustments') { {{ 'INV.ACTION_NEW_ADJUSTMENT' | translate }} }
                @default { {{ 'INV.ACTION_NEW_COUNT' | translate }} }
              }
            </h2>
            <button type="button" class="mise-btn mise-btn-ghost erp-btn-sm" [attr.aria-label]="'COMMON.CLOSE' | translate" (click)="closeDrawer()">
              <svg lucideX [size]="18"></svg>
            </button>
          </div>

          <div class="erp-drawer-body">
            @if (drawerError()) {
              <div class="mise-alert mise-alert-danger" role="alert" data-testid="ops-drawer-error">{{ drawerError() }}</div>
            }

            @if (tab() === 'transfers') {
              @if (companyWarehouses().length < 2) {
                <div class="mise-alert mise-alert-warm" role="status" data-testid="trf-single-wh-notice">
                  <div class="mise-alert-body">
                    <svg lucideTriangleAlert [size]="16" style="flex-shrink:0;margin-top:1px"></svg>
                    <span>{{ 'INV.SINGLE_WH_NOTICE' | translate }}</span>
                  </div>
                  @if (tenant.hasPermission('admin.settings')) {
                    <a routerLink="/organization" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="closeDrawer()">
                      {{ 'INV.SINGLE_WH_LINK' | translate }}
                    </a>
                  }
                </div>
              } @else {
              <div class="erp-form-grid">
                <div>
                  <label class="mise-label" for="trf-src">{{ 'INV.FIELD_SOURCE_WH' | translate }}</label>
                  <select id="trf-src" class="mise-select" [(ngModel)]="trfForm.source_warehouse" (ngModelChange)="clearErr('dest_warehouse')" data-testid="trf-source-wh">
                    @for (w of tenant.activeBranch()?.warehouses || []; track w.id) {
                      <option [value]="w.id">{{ w.name }}</option>
                    }
                  </select>
                </div>
                <div>
                  <label class="mise-label" for="trf-dst">{{ 'INV.FIELD_DEST_WH' | translate }}</label>
                  <select
                    id="trf-dst"
                    class="mise-select"
                    [(ngModel)]="trfForm.dest_warehouse"
                    (ngModelChange)="clearErr('dest_warehouse')"
                    [attr.aria-invalid]="fieldErrors()['dest_warehouse'] ? 'true' : null"
                    data-testid="trf-dest-wh"
                  >
                    @for (w of companyWarehouses(); track w.id) {
                      <option [value]="w.id">{{ w.branch_name }} — {{ w.name }}</option>
                    }
                  </select>
                  @if (fieldErrors()['dest_warehouse']) {
                    <span class="mise-field-error">{{ fieldErrors()['dest_warehouse'] }}</span>
                  }
                </div>

                <div class="full">
                  <label class="mise-label" for="trf-variant">{{ 'INV.FIELD_VARIANT' | translate }}</label>
                  <mise-variant-picker
                    inputId="trf-variant"
                    [companyId]="tenant.activeCompany()?.id || ''"
                    [branchId]="tenant.activeBranch()?.id || ''"
                    [warehouseId]="trfForm.source_warehouse"
                    [selectedOption]="selectedVariant()"
                    [invalid]="!!fieldErrors()['variant']"
                    (variantSelected)="onVariantPicked($event)"
                  />
                  @if (fieldErrors()['variant']) {
                    <span class="mise-field-error">{{ fieldErrors()['variant'] }}</span>
                  }
                </div>

                <div>
                  <label class="mise-label" for="trf-qty">{{ 'COMMON.QTY' | translate }}</label>
                  <input
                    id="trf-qty"
                    type="text"
                    inputmode="decimal"
                    class="mise-input tabular"
                    [(ngModel)]="trfForm.qty"
                    (ngModelChange)="clearErr('qty')"
                    [attr.aria-invalid]="fieldErrors()['qty'] ? 'true' : null"
                    data-testid="trf-qty"
                  />
                  @if (fieldErrors()['qty']) {
                    <span class="mise-field-error">{{ fieldErrors()['qty'] }}</span>
                  }
                </div>

                <label class="checkbox-field">
                  <input type="checkbox" [(ngModel)]="trfForm.use_in_transit" data-testid="trf-transit" />
                  <span>{{ 'INV.USE_TRANSIT' | translate }}</span>
                </label>

                <div class="full">
                  <label class="mise-label" for="trf-notes">{{ 'COMMON.NOTES' | translate }}</label>
                  <input id="trf-notes" class="mise-input" [(ngModel)]="trfForm.notes" data-testid="trf-notes" />
                </div>
              </div>
              }
            } @else if (tab() === 'adjustments') {
              <div class="erp-form-grid">
                <div>
                  <label class="mise-label" for="adj-wh">{{ 'INV.FIELD_WAREHOUSE' | translate }}</label>
                  <select id="adj-wh" class="mise-select" [(ngModel)]="adjForm.warehouse">
                    @for (w of tenant.activeBranch()?.warehouses || []; track w.id) {
                      <option [value]="w.id">{{ w.name }}</option>
                    }
                  </select>
                </div>
                <div>
                  <label class="mise-label" for="adj-reason">{{ 'INV.COL_REASON' | translate }}</label>
                  <select id="adj-reason" class="mise-select" [(ngModel)]="adjForm.reason">
                    @for (r of adjReasons; track r) {
                      <option [value]="r">{{ 'ADJ.' + r | translate }}</option>
                    }
                  </select>
                </div>
                <div class="full">
                  <label class="mise-label" for="adj-variant">{{ 'INV.FIELD_VARIANT' | translate }}</label>
                  <mise-variant-picker
                    inputId="adj-variant"
                    [companyId]="tenant.activeCompany()?.id || ''"
                    [branchId]="tenant.activeBranch()?.id || ''"
                    [warehouseId]="adjForm.warehouse"
                    [selectedOption]="selectedVariant()"
                    [invalid]="!!fieldErrors()['variant']"
                    (variantSelected)="onVariantPicked($event)"
                  />
                  @if (fieldErrors()['variant']) {
                    <span class="mise-field-error">{{ fieldErrors()['variant'] }}</span>
                  }
                </div>
                <div>
                  <label class="mise-label" for="adj-qty">{{ 'COMMON.QTY' | translate }}</label>
                  <input
                    id="adj-qty"
                    type="text"
                    inputmode="decimal"
                    class="mise-input tabular"
                    [(ngModel)]="adjForm.qty"
                    (ngModelChange)="clearErr('qty')"
                    [attr.aria-invalid]="fieldErrors()['qty'] ? 'true' : null"
                  />
                  @if (fieldErrors()['qty']) {
                    <span class="mise-field-error">{{ fieldErrors()['qty'] }}</span>
                  }
                </div>
                <div class="full">
                  <label class="mise-label" for="adj-notes">{{ 'COMMON.NOTES' | translate }}</label>
                  <input id="adj-notes" class="mise-input" [(ngModel)]="adjForm.notes" />
                </div>
              </div>
            } @else if (tab() === 'counts') {
              <div class="erp-form-grid">
                <div class="full">
                  @if (countSnapshotLoading()) {
                    <div class="mise-alert mise-alert-info" data-testid="cnt-snapshot-loading">{{ 'INV.SNAP_CAPTURING' | translate }}</div>
                  } @else if (countSnapshotError()) {
                    <div class="mise-alert mise-alert-danger" data-testid="cnt-snapshot-error">
                      <span>{{ countSnapshotError() }}</span>
                      <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" data-testid="cnt-snapshot-retry" (click)="captureCountSnapshot()">{{ 'COMMON.RETRY' | translate }}</button>
                    </div>
                  } @else if (countSnapshot(); as snap) {
                    <div class="mise-alert mise-alert-info" data-testid="cnt-snapshot-ready">
                      <span>{{ 'INV.SNAP_READY' | translate }} <strong class="tabular">{{ dateTime(snap.captured_at) }}</strong> ({{ snap.location_code }} · {{ snap.lines_count }})</span>
                      <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" data-testid="cnt-snapshot-refresh" (click)="captureCountSnapshot()">{{ 'INV.SNAP_REFRESH' | translate }}</button>
                    </div>
                  }
                </div>
                <div>
                  <label class="mise-label" for="cnt-wh">{{ 'INV.FIELD_WAREHOUSE' | translate }}</label>
                  <select id="cnt-wh" class="mise-select" [(ngModel)]="cntForm.warehouse" (ngModelChange)="onCountWarehouseChange()">
                    @for (w of tenant.activeBranch()?.warehouses || []; track w.id) {
                      <option [value]="w.id">{{ w.name }}</option>
                    }
                  </select>
                </div>
                <div>
                  <label class="mise-label" for="cnt-qty">{{ 'INV.COL_CNT_QTY' | translate }}</label>
                  <input
                    id="cnt-qty"
                    type="text"
                    inputmode="decimal"
                    class="mise-input tabular"
                    [(ngModel)]="cntForm.counted_qty"
                    (ngModelChange)="clearErr('qty')"
                    [attr.aria-invalid]="fieldErrors()['qty'] ? 'true' : null"
                  />
                  <span class="mise-field-hint">{{ 'INV.COUNT_HINT' | translate }}</span>
                  @if (fieldErrors()['qty']) {
                    <span class="mise-field-error">{{ fieldErrors()['qty'] }}</span>
                  }
                </div>
                <div class="full">
                  <label class="mise-label" for="cnt-variant">{{ 'INV.FIELD_VARIANT' | translate }}</label>
                  <mise-variant-picker
                    inputId="cnt-variant"
                    [companyId]="tenant.activeCompany()?.id || ''"
                    [branchId]="tenant.activeBranch()?.id || ''"
                    [warehouseId]="cntForm.warehouse"
                    [selectedOption]="selectedVariant()"
                    [invalid]="!!fieldErrors()['variant']"
                    (variantSelected)="onVariantPicked($event)"
                  />
                  @if (fieldErrors()['variant']) {
                    <span class="mise-field-error">{{ fieldErrors()['variant'] }}</span>
                  }
                </div>
                <div class="full">
                  <label class="mise-label" for="cnt-notes">{{ 'COMMON.NOTES' | translate }}</label>
                  <input id="cnt-notes" class="mise-input" [(ngModel)]="cntForm.notes" />
                </div>
              </div>
            }
          </div>

          <div class="erp-drawer-foot">
            <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="closeDrawer()">{{ 'COMMON.CANCEL' | translate }}</button>
            <button
              type="button"
              class="mise-btn mise-btn-primary erp-btn-sm"
              [disabled]="submitting() || (tab() === 'transfers' && companyWarehouses().length < 2) || (tab() === 'counts' && (!countSnapshot() || countSnapshotLoading()))"
              (click)="saveDoc()"
              data-testid="ops-save-btn"
            >
              {{ 'COMMON.SAVE' | translate }}
            </button>
          </div>
        </div>
      </div>
    }

    @if (pendingConfirm(); as pc) {
      <mise-confirm-dialog
        [title]="pc.title"
        [message]="pc.message"
        [confirmLabel]="pc.confirmLabel"
        [danger]="pc.danger"
        [busy]="submitting()"
        [details]="pc.details"
        (cancel)="pendingConfirm.set(null)"
        (confirm)="executeConfirm()"
      />
    }
  `,
  styles: `
    .checkbox-field {
      display: flex;
      align-items: center;
      gap: 8px;
      min-height: 38px;
      align-self: end;
      font-size: 13px;
      cursor: pointer;
    }
  `,
})
export class InventoryOpsComponent implements OnDestroy {
  private readonly route = inject(ActivatedRoute);
  private readonly erp = inject(ErpApiService);
  readonly tenant = inject(TenantService);
  readonly i18n = inject(I18nService);
  private readonly translate = inject(TranslateService);

  readonly tab = signal<OpsTab>('movements');
  readonly drawerOpen = signal(false);
  readonly submitting = signal(false);
  readonly toastMsg = signal('');
  readonly errorMsg = signal('');
  readonly drawerError = signal('');
  readonly fieldErrors = signal<Record<string, string>>({});
  readonly selectedVariant = signal<VariantOption | null>(null);
  readonly pendingConfirm = signal<PendingConfirm | null>(null);

  readonly movements = signal<StockMovement[]>([]);
  readonly receipts = signal<GoodsReceipt[]>([]);
  readonly transfers = signal<StockTransfer[]>([]);
  readonly adjustments = signal<StockAdjustment[]>([]);
  readonly counts = signal<InventoryCount[]>([]);

  readonly movTypes = ['receipt', 'issue', 'transfer_out', 'transfer_in', 'adjustment_in', 'adjustment_out', 'damage_out', 'quarantine_in', 'quarantine_out', 'count_gain', 'count_loss'];
  readonly adjReasons = ['write_off', 'damage', 'quarantine', 'quarantine_release', 'correction_in', 'correction_out', 'opening_balance'];

  search = '';
  movType = '';
  trfForm = { source_warehouse: '', dest_warehouse: '', qty: '1', use_in_transit: false, notes: '' };
  adjForm = { warehouse: '', reason: 'write_off', qty: '1', notes: '' };
  cntForm = { warehouse: '', counted_qty: '0', notes: '' };
  readonly countSnapshot = signal<InventoryCountSnapshot | null>(null);
  readonly countSnapshotLoading = signal(false);
  readonly countSnapshotError = signal('');
  private snapSeq = 0;

  private lastOpener: HTMLElement | null = null;
  private reqSeq = 0;
  private readonly routeSub;

  constructor() {
    this.routeSub = this.route.data.subscribe((d) => {
      this.tab.set((d['tab'] as OpsTab) || 'movements');
      this.drawerOpen.set(false);
      this.reload();
    });
    effect(() => {
      const branch = this.tenant.activeBranch();
      const version = this.tenant.scopeVersion();
      void version;
      if (!branch) return;
      const whId = branch.warehouses[0]?.id ?? '';
      const otherWh = this.companyWarehouses().find((w) => w.id !== whId)?.id ?? '';
      this.trfForm.source_warehouse = whId;
      this.trfForm.dest_warehouse = otherWh;
      this.adjForm.warehouse = whId;
      this.cntForm.warehouse = whId;
      this.selectedVariant.set(null);
      this.movements.set([]);
      this.receipts.set([]);
      this.transfers.set([]);
      this.adjustments.set([]);
      this.counts.set([]);
      this.reload();
    });
  }

  ngOnDestroy(): void {
    this.routeSub.unsubscribe();
  }

  @HostListener('document:keydown.escape')
  onEscape(): void {
    if (this.pendingConfirm()) return;
    if (this.drawerOpen()) this.closeDrawer();
  }

  companyWarehouses() {
    const compId = this.tenant.activeCompany()?.id;
    return this.tenant.branches().filter((b) => b.company === compId).flatMap((b) => b.warehouses);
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

  dateTime(iso: string | null | undefined): string {
    return formatDateTime(iso, this.i18n.currentLang());
  }

  openDrawer(): void {
    this.lastOpener = document.activeElement as HTMLElement | null;
    this.selectedVariant.set(null);
    this.drawerError.set('');
    this.fieldErrors.set({});
    this.countSnapshot.set(null);
    this.countSnapshotError.set('');
    this.drawerOpen.set(true);
    if (this.tab() === 'counts') {
      this.captureCountSnapshot();
    }
  }

  onCountWarehouseChange(): void {
    this.selectedVariant.set(null);
    this.captureCountSnapshot();
  }

  captureCountSnapshot(): void {
    const wh = this.cntForm.warehouse;
    if (!wh) {
      this.countSnapshot.set(null);
      return;
    }
    const seq = ++this.snapSeq;
    this.countSnapshotLoading.set(true);
    this.countSnapshotError.set('');
    this.countSnapshot.set(null);
    this.erp.createCountSnapshot({ warehouse: wh }).subscribe({
      next: (snap) => {
        if (seq !== this.snapSeq) return;
        this.countSnapshot.set(snap);
        this.countSnapshotLoading.set(false);
      },
      error: (err) => {
        if (seq !== this.snapSeq) return;
        this.countSnapshotLoading.set(false);
        this.countSnapshotError.set(
          parseApiError(err, this.translate.instant('INV.SNAP_ERROR'), 'Нет связи с сервером.').message
        );
      },
    });
  }

  closeDrawer(): void {
    this.drawerOpen.set(false);
    this.drawerError.set('');
    this.fieldErrors.set({});
    const opener = this.lastOpener;
    this.lastOpener = null;
    queueMicrotask(() => opener?.focus?.());
  }

  onVariantPicked(opt: VariantOption | null): void {
    this.selectedVariant.set(opt);
    this.clearErr('variant');
    this.clearErr('qty');
  }

  clearErr(key: string): void {
    this.fieldErrors.update((fe) => {
      const next = { ...fe };
      delete next[key];
      return next;
    });
  }

  reload(preserveError = false): void {
    const branch = this.tenant.activeBranch();
    const company = this.tenant.activeCompany();
    if (!branch || !company) return;
    const seq = ++this.reqSeq;
    if (!preserveError) this.errorMsg.set('');

    this.erp
      .getMovements({ branch_id: branch.id, movement_type: this.movType, search: this.search, page_size: 40 })
      .pipe(catchError(() => of(null)))
      .subscribe((r) => {
        if (seq !== this.reqSeq) return;
        if (r) this.movements.set(r.results);
      });
    if (this.tenant.hasPermission('purchasing.view')) {
      this.erp
        .getGoodsReceipts({ company_id: company.id, branch_id: branch.id })
        .pipe(catchError(() => of(null)))
        .subscribe((r) => {
          if (seq !== this.reqSeq) return;
          if (r) this.receipts.set(r.results);
        });
    }
    this.erp
      .getTransfers(branch.id)
      .pipe(catchError(() => of(null)))
      .subscribe((r) => {
        if (seq !== this.reqSeq) return;
        if (r) this.transfers.set(r);
      });
    this.erp
      .getAdjustments(branch.id)
      .pipe(catchError(() => of(null)))
      .subscribe((r) => {
        if (seq !== this.reqSeq) return;
        if (r) this.adjustments.set(r);
      });
    this.erp
      .getCounts(branch.id)
      .pipe(catchError(() => of(null)))
      .subscribe((r) => {
        if (seq !== this.reqSeq) return;
        if (r) this.counts.set(r);
      });
  }

  saveDoc(): void {
    if (this.submitting()) return;
    const opt = this.selectedVariant();
    const errs: Record<string, string> = {};
    const l = this.i18n.currentLang();
    if (!opt) {
      errs['variant'] = l === 'az' ? 'Siyahıdan mal və variant seçin.' : l === 'en' ? 'Select a product and variant.' : 'Выберите товар и вариант из списка.';
    }

    let req: Observable<unknown>;
    if (this.tab() === 'transfers') {
      if (this.companyWarehouses().length < 2) {
        errs['dest_warehouse'] = this.translate.instant('INV.SINGLE_WH_NOTICE');
        this.fieldErrors.set(errs);
        return;
      }
      const qtyNorm = String(this.trfForm.qty).trim().replace(',', '.');
      if (opt && opt.trackInventory && opt.stockStatus === 'error') {
        errs['variant'] = this.translate.instant('INV.STOCK_CHECK_REQUIRED');
      }
      if (!this.trfForm.dest_warehouse || this.trfForm.source_warehouse === this.trfForm.dest_warehouse) {
        errs['dest_warehouse'] = l === 'az' ? 'Fərqli anbarlar seçin.' : l === 'en' ? 'Select different warehouses.' : 'Выберите разные склады отправления и назначения.';
      }
      if (!qtyNorm || compareDecimal(qtyNorm, '0') <= 0) {
        errs['qty'] = l === 'az' ? 'Sıfırdan böyük miqdar daxil edin.' : l === 'en' ? 'Enter a quantity greater than zero.' : 'Введите количество больше нуля.';
      } else if (opt && opt.trackInventory && opt.stockStatus !== 'error' && opt.availableQty !== null && compareDecimal(qtyNorm, opt.availableQty) > 0) {
        errs['qty'] = l === 'az'
          ? `Miqdar əlçatan qalıqdan çoxdur (${formatQty(opt.availableQty, l)}).`
          : l === 'en'
            ? `Quantity exceeds available stock (${formatQty(opt.availableQty, l)}).`
            : `Количество превышает доступный остаток (${formatQty(opt.availableQty, l)}).`;
      }
      if (Object.keys(errs).length > 0) {
        this.fieldErrors.set(errs);
        return;
      }
      req = this.erp.createTransfer({
        source_warehouse: this.trfForm.source_warehouse,
        dest_warehouse: this.trfForm.dest_warehouse,
        use_in_transit: this.trfForm.use_in_transit,
        notes: this.trfForm.notes,
        lines: [{ variant: opt!.variantId, qty: qtyNorm }],
      });
    } else if (this.tab() === 'adjustments') {
      const qtyNorm = String(this.adjForm.qty).trim().replace(',', '.');
      if (opt && opt.trackInventory && opt.stockStatus === 'error') {
        errs['variant'] = this.translate.instant('INV.STOCK_CHECK_REQUIRED');
      }
      if (!qtyNorm || compareDecimal(qtyNorm, '0') <= 0) {
        errs['qty'] = l === 'az' ? 'Sıfırdan böyük miqdar daxil edin.' : l === 'en' ? 'Enter a quantity greater than zero.' : 'Введите количество больше нуля.';
      }
      if (Object.keys(errs).length > 0) {
        this.fieldErrors.set(errs);
        return;
      }
      req = this.erp.createAdjustment({
        warehouse: this.adjForm.warehouse,
        reason: this.adjForm.reason,
        notes: this.adjForm.notes,
        lines: [{ variant: opt!.variantId, qty: qtyNorm }],
      });
    } else {
      const snap = this.countSnapshot();
      if (!snap) {
        this.drawerError.set(this.translate.instant('INV.SNAP_REQUIRED'));
        return;
      }
      const qtyNorm = String(this.cntForm.counted_qty).trim().replace(',', '.');
      if (!qtyNorm || compareDecimal(qtyNorm, '0') < 0) {
        errs['qty'] = l === 'az' ? 'Faktiki miqdar mənfi ola bilməz.' : l === 'en' ? 'Counted quantity cannot be negative.' : 'Фактическое количество не может быть отрицательным.';
      }
      if (Object.keys(errs).length > 0) {
        this.fieldErrors.set(errs);
        return;
      }
      req = this.erp.createCount({
        warehouse: this.cntForm.warehouse,
        snapshot_id: snap.id,
        notes: this.cntForm.notes,
        lines: [{ variant: opt!.variantId, counted_qty: qtyNorm }],
      });
    }

    this.submitting.set(true);
    this.drawerError.set('');
    req.subscribe({
      next: () => {
        this.submitting.set(false);
        this.closeDrawer();
        this.flash(l === 'az' ? 'Sənəd qaralaması yaradıldı.' : l === 'en' ? 'Draft document created.' : 'Черновик документа создан.');
        this.reload();
      },
      error: (err) => {
        this.submitting.set(false);
        const parsed = parseApiError(err, 'Не удалось сохранить документ.', 'Нет связи с сервером.');
        this.drawerError.set(parsed.message);
      },
    });
  }

  askPostTransfer(t: StockTransfer): void {
    const l = this.i18n.currentLang();
    const totalQty = t.lines.map((ln) => `${formatQty(ln.qty, l)} (${ln.variant_sku})`).join(', ');
    this.pendingConfirm.set({
      title: l === 'az' ? 'Transfer keçirilsin?' : l === 'en' ? 'Post this transfer?' : 'Провести перемещение?',
      message: l === 'az' ? 'Qalıqlar mənbə anbardan silinəcək.' : l === 'en' ? 'Stock will be deducted from source warehouse.' : 'Остатки будут списаны со склада-источника. Действие необратимо.',
      confirmLabel: l === 'az' ? 'Transferi keçir' : l === 'en' ? 'Post transfer' : 'Провести перемещение',
      danger: true,
      details: [
        { label: l === 'az' ? 'Əməliyyat' : l === 'en' ? 'Action' : 'Действие', value: t.number },
        { label: l === 'az' ? 'Anbar' : l === 'en' ? 'Warehouse' : 'Склад', value: `${t.source_warehouse_name} → ${t.dest_warehouse_name}` },
        { label: l === 'az' ? 'Miqdar' : l === 'en' ? 'Quantity' : 'Количество', value: totalQty || '—' },
      ],
      run: () => this.erp.postTransfer(t.id),
      doneMsg: l === 'az' ? 'Transfer keçirildi.' : l === 'en' ? 'Transfer posted.' : 'Перемещение проведено.',
    });
  }

  askReceiveTransfer(t: StockTransfer): void {
    const l = this.i18n.currentLang();
    const totalQty = t.lines.map((ln) => `${formatQty(ln.qty, l)} (${ln.variant_sku})`).join(', ');
    this.pendingConfirm.set({
      title: l === 'az' ? 'Transfer anbara qəbul edilsin?' : l === 'en' ? 'Receive transfer?' : 'Принять перемещение на склад?',
      message: l === 'az' ? 'Mal təyinat anbarına daxil ediləcək.' : l === 'en' ? 'Items will enter the destination warehouse.' : 'Товар будет перенесён из зоны «В пути» на склад назначения.',
      confirmLabel: l === 'az' ? 'Anbara qəbul et' : l === 'en' ? 'Receive stock' : 'Принять на склад',
      danger: false,
      details: [
        { label: l === 'az' ? 'Əməliyyat' : l === 'en' ? 'Action' : 'Действие', value: t.number },
        { label: l === 'az' ? 'Anbar' : l === 'en' ? 'Warehouse' : 'Склад', value: t.dest_warehouse_name },
        { label: l === 'az' ? 'Miqdar' : l === 'en' ? 'Quantity' : 'Количество', value: totalQty || '—' },
      ],
      run: () => this.erp.receiveTransfer(t.id),
      doneMsg: l === 'az' ? 'Mal anbara qəbul edildi.' : l === 'en' ? 'Stock received.' : 'Товар принят на склад.',
    });
  }

  askPostAdjustment(a: StockAdjustment): void {
    const l = this.i18n.currentLang();
    const totalQty = a.lines.map((ln) => `${formatQty(ln.qty, l)} (${ln.variant_sku})`).join(', ');
    this.pendingConfirm.set({
      title: l === 'az' ? 'Sənəd keçirilsin?' : l === 'en' ? 'Post this adjustment?' : 'Провести корректировку?',
      message: l === 'az' ? 'Əməliyyat anbar qalığını dəyişəcək.' : l === 'en' ? 'Stock balances will be updated.' : 'Операция изменит складской остаток и зафиксируется в журнале.',
      confirmLabel: l === 'az' ? 'Keçir' : l === 'en' ? 'Post' : 'Провести',
      danger: a.reason === 'write_off' || a.reason === 'damage' || a.reason === 'correction_out',
      details: [
        { label: l === 'az' ? 'Əməliyyat' : l === 'en' ? 'Action' : 'Действие', value: `${a.number} (${this.translate.instant('ADJ.' + a.reason)})` },
        { label: l === 'az' ? 'Anbar' : l === 'en' ? 'Warehouse' : 'Склад', value: `${a.warehouse_name} · ${a.location_code}` },
        { label: l === 'az' ? 'Miqdar' : l === 'en' ? 'Quantity' : 'Количество', value: totalQty || '—' },
      ],
      run: () => this.erp.postAdjustment(a.id),
      doneMsg: l === 'az' ? 'Düzəliş keçirildi.' : l === 'en' ? 'Adjustment posted.' : 'Корректировка проведена.',
    });
  }

  askPostCount(c: InventoryCount): void {
    const l = this.i18n.currentLang();
    const totalQty = c.lines.map((ln) => `${formatQty(ln.counted_qty, l)} (${ln.variant_sku})`).join(', ');
    this.pendingConfirm.set({
      title: l === 'az' ? 'İnventarizasiya keçirilsin?' : l === 'en' ? 'Post inventory count?' : 'Провести инвентаризацию?',
      message: l === 'az' ? 'Fərqlər hərəkət jurnalına yazılacaq.' : l === 'en' ? 'Variances will be posted to the ledger.' : 'Расхождения между учётом и фактом будут записаны в журнал.',
      confirmLabel: l === 'az' ? 'Yoxlamanı keçir' : l === 'en' ? 'Post count' : 'Провести сверку',
      danger: false,
      details: [
        { label: l === 'az' ? 'Əməliyyat' : l === 'en' ? 'Action' : 'Действие', value: c.number },
        { label: l === 'az' ? 'Anbar' : l === 'en' ? 'Warehouse' : 'Склад', value: `${c.warehouse_name} · ${c.location_code}` },
        { label: l === 'az' ? 'Miqdar' : l === 'en' ? 'Quantity' : 'Количество', value: totalQty || '—' },
      ],
      run: () => this.erp.postCount(c.id),
      doneMsg: l === 'az' ? 'İnventarizasiya keçirildi.' : l === 'en' ? 'Count posted.' : 'Инвентаризация проведена.',
    });
  }

  executeConfirm(): void {
    const pc = this.pendingConfirm();
    if (!pc || this.submitting()) return;
    this.submitting.set(true);
    pc.run().subscribe({
      next: () => {
        this.submitting.set(false);
        this.pendingConfirm.set(null);
        this.flash(pc.doneMsg);
        this.reload();
      },
      error: (err) => {
        this.submitting.set(false);
        this.pendingConfirm.set(null);
        if (err?.status === 409 && err?.error?.code === 'stale_inventory_count') {
          const conflicts: Array<{ sku?: string; baseline_qty?: string; current_qty?: string }> = err.error.conflicts || [];
          const summary = conflicts
            .map((c) => `${c.sku || '?'}: ${c.baseline_qty ?? '?'} → ${c.current_qty ?? '?'}`)
            .join(', ');
          const baseMsg = this.translate.instant('INV.COUNT_STALE');
          this.errorMsg.set(summary ? `${baseMsg} (${summary})` : baseMsg);
          this.reload(true);
          return;
        }
        this.errorMsg.set(parseApiError(err, 'Ошибка проведения операции.', 'Нет связи с сервером.').message);
      },
    });
  }

  private flash(msg: string): void {
    this.toastMsg.set(msg);
    setTimeout(() => this.toastMsg.set(''), 3000);
  }
}
