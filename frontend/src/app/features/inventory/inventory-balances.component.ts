import { Component, HostListener, OnDestroy, effect, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { ActivatedRoute } from '@angular/router';
import { LucideRefreshCw, LucideSearch, LucideTriangleAlert, LucideWarehouse, LucideX } from '@lucide/angular';
import { TranslatePipe } from '@ngx-translate/core';
import { catchError, of } from 'rxjs';

import { ErpApiService } from '../../core/erp-api.service';
import { StockBalance, StockBatch, StockReservation } from '../../core/erp.models';
import { compareDecimal, formatMoney, formatQty, formatShortDate, parseApiError } from '../../core/format';
import { I18nService } from '../../core/i18n.service';
import { TenantService } from '../../core/tenant.service';
import { ConfirmDialogComponent } from '../../shared/confirm-dialog.component';

@Component({
  selector: 'mise-inventory-balances',
  standalone: true,
  imports: [
    FormsModule,
    TranslatePipe,
    LucideWarehouse,
    LucideSearch,
    LucideRefreshCw,
    LucideX,
    LucideTriangleAlert,
    ConfirmDialogComponent,
  ],
  template: `
    <div class="erp-page fade-in">
      <div class="erp-header">
        <div>
          <h1>{{ 'INV.BALANCES_TITLE' | translate }}</h1>
          <p>{{ 'INV.BALANCES_SUBTITLE' | translate }}</p>
        </div>
        <div class="erp-actions">
          @if (tenant.hasPermission('inventory.manage')) {
            <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" [disabled]="rebuilding()" (click)="rebuild()">
              <svg lucideRefreshCw [size]="14"></svg>
              {{ 'INV.ACTION_REBUILD' | translate }}
            </button>
          }
        </div>
      </div>

      @if (toastMsg()) {
        <div class="mise-alert mise-alert-success" role="status">{{ toastMsg() }}</div>
      }
      @if (errorMsg()) {
        <div class="mise-alert mise-alert-danger" role="alert">
          <div class="mise-alert-body">
            <svg lucideTriangleAlert [size]="16" style="flex-shrink:0;margin-top:1px"></svg>
            <span>{{ errorMsg() }}</span>
          </div>
          <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="reload(page())">{{ 'COMMON.RETRY' | translate }}</button>
        </div>
      }

      <div class="erp-tabs">
        <button type="button" class="erp-tab" [class.active]="subTab() === 'balances'" (click)="subTab.set('balances')">{{ 'INV.TAB_BALANCES' | translate }}</button>
        <button type="button" class="erp-tab" [class.active]="subTab() === 'batches'" (click)="subTab.set('batches')">{{ 'INV.TAB_BATCHES' | translate }}</button>
        <button type="button" class="erp-tab" [class.active]="subTab() === 'reservations'" (click)="subTab.set('reservations')">{{ 'INV.TAB_RESERVATIONS' | translate }}</button>
      </div>

      <section class="erp-panel">
        @if (subTab() === 'balances') {
          <div class="erp-toolbar">
            <div class="erp-filters">
              <div class="erp-search">
                <svg lucideSearch [size]="15"></svg>
                <input class="mise-input" [placeholder]="'CATALOG.SEARCH_PLACEHOLDER' | translate" [(ngModel)]="search" (keyup.enter)="reload(1)" />
              </div>
              <select class="erp-select-sm" [(ngModel)]="locType" (change)="reload(1)">
                <option value="">{{ 'INV.ALL_LOCATIONS' | translate }}</option>
                <option value="main">{{ 'LOC_TYPES.main' | translate }}</option>
                <option value="quarantine">{{ 'LOC_TYPES.quarantine' | translate }}</option>
                <option value="damaged">{{ 'LOC_TYPES.damaged' | translate }}</option>
                <option value="in_transit">{{ 'LOC_TYPES.in_transit' | translate }}</option>
              </select>
              <label class="low-stock-check">
                <input type="checkbox" [(ngModel)]="lowStockOnly" (change)="reload(1)" />
                <span>{{ 'INV.FILTER_LOW_STOCK' | translate }}</span>
              </label>
            </div>
            <span class="tabular text-muted">{{ totalCount() }}</span>
          </div>

          @if (loading()) {
            <div style="padding:16px;display:flex;flex-direction:column;gap:10px;">
              @for (i of [1,2,3,4,5]; track i) { <div class="erp-skeleton-row"></div> }
            </div>
          } @else if (balances().length === 0) {
            <div class="erp-empty">
              <svg lucideWarehouse [size]="28"></svg>
              <h3>{{ (search || locType || lowStockOnly ? 'INV.EMPTY_SEARCH' : 'INV.EMPTY_ROWS') | translate }}</h3>
            </div>
          } @else {
            <div class="desktop-only-table mise-table-wrap">
              <table class="erp-table" data-testid="balances-table">
                <thead>
                  <tr>
                    <th>{{ 'CATALOG.COL_PRODUCT' | translate }}</th>
                    <th>{{ 'INV.COL_WAREHOUSE' | translate }}</th>
                    <th class="num">{{ 'INV.COL_ON_HAND' | translate }}</th>
                    <th class="num">{{ 'INV.COL_RESERVED' | translate }}</th>
                    <th class="num">{{ 'INV.COL_AVAILABLE' | translate }}</th>
                    @if (canViewCost()) {
                      <th class="num">{{ 'INV.COL_AVG_COST' | translate }}</th>
                      <th class="num">{{ 'INV.COL_VALUE' | translate }}</th>
                    }
                    @if (tenant.hasPermission('inventory.manage')) {
                      <th>{{ 'COMMON.ACTIONS' | translate }}</th>
                    }
                  </tr>
                </thead>
                <tbody>
                  @for (b of balances(); track b.id) {
                    <tr class="row-tall">
                      <td>
                        <strong>{{ b.product_name }}</strong>
                        <span class="sub mono">{{ b.variant_sku }}</span>
                      </td>
                      <td>
                        {{ b.warehouse_name }}
                        <span class="sub"><span class="mise-badge mise-badge-neutral">{{ 'LOC_TYPES.' + b.location_type | translate }}</span></span>
                      </td>
                      <td class="num" [class.text-warn]="b.is_low_stock">{{ qty(b.on_hand_qty) }} {{ b.uom_symbol }}</td>
                      <td class="num text-muted">{{ qty(b.reserved_qty) }}</td>
                      <td class="num"><strong>{{ qty(b.available_qty) }}</strong></td>
                      @if (canViewCost()) {
                        <td class="num text-muted">{{ money(b.avg_unit_cost) }}</td>
                        <td class="num">{{ money(b.total_value) }}</td>
                      }
                      @if (tenant.hasPermission('inventory.manage')) {
                        <td>
                          <button type="button" class="mise-btn mise-btn-ghost erp-btn-sm" (click)="openQuickOp(b, 'issue')" [attr.data-testid]="'quick-issue-' + b.variant_sku">{{ 'INV.ACTION_ISSUE' | translate }}</button>
                          <button type="button" class="mise-btn mise-btn-ghost erp-btn-sm" (click)="openQuickOp(b, 'reserve')">{{ 'INV.ACTION_RESERVE' | translate }}</button>
                        </td>
                      }
                    </tr>
                  }
                </tbody>
              </table>
            </div>

            <!-- Mobile expandable list (zero horizontal scrolling) -->
            <div class="mobile-card-list" data-testid="balances-mobile-list">
              @for (b of balances(); track b.id) {
                <div class="m-card" (click)="toggleExpand(b.id)">
                  <div class="m-card-top">
                    <div style="min-width:0">
                      <div class="m-card-title">{{ b.product_name }}</div>
                      <div class="m-card-sub"><span class="mono">{{ b.variant_sku }}</span> · {{ b.warehouse_name }}</div>
                    </div>
                    <div class="m-card-price" [class.text-warn]="b.is_low_stock">{{ qty(b.available_qty) }} {{ b.uom_symbol }}</div>
                  </div>
                  <div class="m-card-meta">
                    <span class="mise-badge mise-badge-neutral">{{ 'LOC_TYPES.' + b.location_type | translate }}</span>
                    <span class="tabular">{{ 'INV.COL_ON_HAND' | translate }}: {{ qty(b.on_hand_qty) }} · {{ 'INV.COL_RESERVED' | translate }}: {{ qty(b.reserved_qty) }}</span>
                  </div>
                  @if (expandedId() === b.id) {
                    <div class="m-card-details" (click)="$event.stopPropagation()">
                      @if (canViewCost()) {
                        <div><span class="m-detail-k">{{ 'INV.COL_AVG_COST' | translate }}</span><span class="m-detail-v">{{ money(b.avg_unit_cost) }}</span></div>
                        <div><span class="m-detail-k">{{ 'INV.COL_VALUE' | translate }}</span><span class="m-detail-v">{{ money(b.total_value) }}</span></div>
                      }
                      @if (tenant.hasPermission('inventory.manage')) {
                        <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="openQuickOp(b, 'issue')">{{ 'INV.ACTION_ISSUE' | translate }}</button>
                        <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="openQuickOp(b, 'reserve')">{{ 'INV.ACTION_RESERVE' | translate }}</button>
                      }
                    </div>
                  }
                </div>
              }
            </div>
          }
        }

        @if (subTab() === 'batches') {
          @if (batches().length === 0) {
            <div class="erp-empty"><p>{{ 'INV.EMPTY_ROWS' | translate }}</p></div>
          } @else {
            <div class="desktop-only-table mise-table-wrap">
              <table class="erp-table" data-testid="batches-table">
                <thead>
                  <tr>
                    <th>{{ 'INV.COL_BATCH' | translate }}</th>
                    <th>{{ 'CATALOG.COL_PRODUCT' | translate }}</th>
                    <th>{{ 'INV.COL_WAREHOUSE' | translate }}</th>
                    <th>{{ 'INV.COL_EXPIRY' | translate }}</th>
                    <th class="num">{{ 'INV.COL_ON_HAND' | translate }}</th>
                    @if (canViewCost()) {
                      <th class="num">{{ 'INV.COL_AVG_COST' | translate }}</th>
                      <th class="num">{{ 'INV.COL_VALUE' | translate }}</th>
                    }
                  </tr>
                </thead>
                <tbody>
                  @for (bt of batches(); track bt.id) {
                    <tr class="row-tall">
                      <td><strong class="mono">{{ bt.batch_number }}</strong><span class="sub tabular">{{ shortDate(bt.received_at) }}</span></td>
                      <td>{{ bt.product_name }}<span class="sub mono">{{ bt.variant_sku }}</span></td>
                      <td>{{ bt.warehouse_name }} · {{ bt.location_code }}</td>
                      <td class="num text-muted">{{ bt.expiry_date ? shortDate(bt.expiry_date) : '—' }}</td>
                      <td class="num">{{ qty(bt.remaining_qty) }} / {{ qty(bt.initial_qty) }}</td>
                      @if (canViewCost()) {
                        <td class="num text-muted">{{ money(bt.unit_cost) }}</td>
                        <td class="num">{{ money(bt.remaining_value) }}</td>
                      }
                    </tr>
                  }
                </tbody>
              </table>
            </div>
            <div class="mobile-card-list">
              @for (bt of batches(); track bt.id) {
                <div class="m-card">
                  <div class="m-card-top">
                    <div>
                      <div class="m-card-title mono">{{ bt.batch_number }}</div>
                      <div class="m-card-sub">{{ bt.product_name }} · {{ bt.warehouse_name }}</div>
                    </div>
                    <span class="m-card-price">{{ qty(bt.remaining_qty) }}</span>
                  </div>
                  @if (canViewCost()) {
                    <div class="m-card-meta"><span class="tabular">{{ shortDate(bt.received_at) }}</span><span class="tabular">{{ money(bt.remaining_value) }}</span></div>
                  }
                </div>
              }
            </div>
          }
        }

        @if (subTab() === 'reservations') {
          @if (reservations().length === 0) {
            <div class="erp-empty"><p>{{ 'INV.EMPTY_ROWS' | translate }}</p></div>
          } @else {
            <div class="desktop-only-table mise-table-wrap">
              <table class="erp-table" data-testid="reservations-table">
                <thead>
                  <tr>
                    <th>{{ 'CATALOG.COL_PRODUCT' | translate }}</th>
                    <th>{{ 'INV.COL_WAREHOUSE' | translate }}</th>
                    <th class="num">{{ 'COMMON.QTY' | translate }}</th>
                    <th>{{ 'COMMON.STATUS' | translate }}</th>
                    <th>{{ 'COMMON.ACTIONS' | translate }}</th>
                  </tr>
                </thead>
                <tbody>
                  @for (r of reservations(); track r.id) {
                    <tr class="row-tall">
                      <td><strong>{{ r.product_name }}</strong><span class="sub mono">{{ r.variant_sku }}</span></td>
                      <td>{{ r.warehouse_name }} · {{ r.location_code }}</td>
                      <td class="num">{{ qty(r.qty) }}</td>
                      <td><span class="mise-badge" [class.mise-badge-teal]="r.status === 'active'" [class.mise-badge-neutral]="r.status !== 'active'">{{ 'STATUS.' + r.status | translate }}</span></td>
                      <td>
                        @if (r.status === 'active' && tenant.hasPermission('inventory.manage')) {
                          <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="release(r.id)">{{ 'INV.RELEASE' | translate }}</button>
                        }
                      </td>
                    </tr>
                  }
                </tbody>
              </table>
            </div>
            <div class="mobile-card-list">
              @for (r of reservations(); track r.id) {
                <div class="m-card">
                  <div class="m-card-top">
                    <div>
                      <div class="m-card-title">{{ r.product_name }}</div>
                      <div class="m-card-sub"><span class="mono">{{ r.variant_sku }}</span> · {{ r.warehouse_name }}</div>
                    </div>
                    <span class="m-card-price">{{ qty(r.qty) }}</span>
                  </div>
                  <div class="m-card-meta">
                    <span class="mise-badge" [class.mise-badge-teal]="r.status === 'active'" [class.mise-badge-neutral]="r.status !== 'active'">{{ 'STATUS.' + r.status | translate }}</span>
                    @if (r.status === 'active' && tenant.hasPermission('inventory.manage')) {
                      <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="release(r.id)">{{ 'INV.RELEASE' | translate }}</button>
                    }
                  </div>
                </div>
              }
            </div>
          }
        }
      </section>
    </div>

    @if (opBalance(); as ob) {
      <div class="erp-drawer-backdrop" (click)="opBalance.set(null)">
        <div class="erp-drawer" role="dialog" aria-modal="true" (click)="$event.stopPropagation()">
          <div class="erp-drawer-head">
            <h2>{{ (opMode() === 'issue' ? 'INV.ACTION_ISSUE' : 'INV.ACTION_RESERVE') | translate }} — {{ ob.variant_sku }}</h2>
            <button type="button" class="mise-btn mise-btn-ghost erp-btn-sm" [attr.aria-label]="'COMMON.CLOSE' | translate" (click)="opBalance.set(null)"><svg lucideX [size]="18"></svg></button>
          </div>
          <div class="erp-drawer-body">
            @if (opError()) {
              <div class="mise-alert mise-alert-danger" role="alert">{{ opError() }}</div>
            }
            <p class="text-muted" style="margin:0">
              <strong>{{ ob.product_name }}</strong> · {{ ob.warehouse_name }} ({{ 'INV.COL_AVAILABLE' | translate }}: <strong class="tabular">{{ qty(ob.available_qty) }} {{ ob.uom_symbol }}</strong>)
            </p>
            <div>
              <label class="mise-label" for="op-qty">{{ 'COMMON.QTY' | translate }}</label>
              <input id="op-qty" type="text" inputmode="decimal" class="mise-input tabular" [(ngModel)]="opQty" data-testid="quick-op-qty" />
            </div>
            <div>
              <label class="mise-label" for="op-notes">{{ 'COMMON.NOTES' | translate }}</label>
              <input id="op-notes" class="mise-input" [(ngModel)]="opNotes" />
            </div>
          </div>
          <div class="erp-drawer-foot">
            <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="opBalance.set(null)">{{ 'COMMON.CANCEL' | translate }}</button>
            <button type="button" class="mise-btn erp-btn-sm" [class.mise-btn-danger]="opMode() === 'issue'" [class.mise-btn-primary]="opMode() !== 'issue'" [disabled]="submitting()" (click)="submitQuickOp()" data-testid="quick-op-submit">
              {{ (opMode() === 'issue' ? 'INV.ACTION_ISSUE' : 'COMMON.SAVE') | translate }}
            </button>
          </div>
        </div>
      </div>
    }

    @if (issueConfirmOpen() && opBalance(); as ob) {
      <mise-confirm-dialog
        [title]="'CONFIRM.ISSUE_TITLE' | translate"
        [message]="'CONFIRM.ISSUE_MSG' | translate"
        [confirmLabel]="'CONFIRM.ISSUE_BTN' | translate"
        [danger]="true"
        [busy]="submitting()"
        [details]="[
          { label: ('CONFIRM.FIELD_ITEM' | translate), value: ob.product_name + ' (' + ob.variant_sku + ')' },
          { label: ('CONFIRM.FIELD_WAREHOUSE' | translate), value: ob.warehouse_name },
          { label: ('CONFIRM.FIELD_QTY' | translate), value: qty(opQty) + ' ' + ob.uom_symbol }
        ]"
        (cancel)="issueConfirmOpen.set(false)"
        (confirm)="executeQuickOp()"
      />
    }
  `,
  styles: `
    .low-stock-check {
      display: inline-flex;
      align-items: center;
      gap: 6px;
      font-size: 13px;
      min-height: 36px;
      cursor: pointer;
    }
  `,
})
export class InventoryBalancesComponent implements OnDestroy {
  private readonly erp = inject(ErpApiService);
  private readonly route = inject(ActivatedRoute);
  readonly tenant = inject(TenantService);
  readonly i18n = inject(I18nService);

  readonly subTab = signal<'balances' | 'batches' | 'reservations'>('balances');
  readonly balances = signal<StockBalance[]>([]);
  readonly batches = signal<StockBatch[]>([]);
  readonly reservations = signal<StockReservation[]>([]);
  readonly totalCount = signal(0);
  readonly page = signal(1);
  readonly loading = signal(false);
  readonly rebuilding = signal(false);
  readonly submitting = signal(false);
  readonly expandedId = signal<string | null>(null);
  readonly toastMsg = signal('');
  readonly errorMsg = signal('');
  readonly opError = signal('');

  readonly opBalance = signal<StockBalance | null>(null);
  readonly opMode = signal<'issue' | 'reserve'>('issue');
  readonly issueConfirmOpen = signal(false);
  opQty = '1';
  opNotes = '';
  search = '';
  locType = '';
  lowStockOnly = false;

  private reqSeq = 0;
  private readonly qpSub;

  constructor() {
    this.qpSub = this.route.queryParamMap.subscribe((qp) => {
      this.lowStockOnly = qp.get('low_stock') === 'true';
      if (this.tenant.activeBranch()) this.reload(1);
    });
    effect(() => {
      const branch = this.tenant.activeBranch();
      const version = this.tenant.scopeVersion();
      void version;
      if (!branch) return;
      this.balances.set([]);
      this.batches.set([]);
      this.reservations.set([]);
      this.opBalance.set(null);
      this.expandedId.set(null);
      this.reload(1);
    });
  }

  ngOnDestroy(): void {
    this.qpSub.unsubscribe();
  }

  @HostListener('document:keydown.escape')
  onEsc(): void {
    if (this.issueConfirmOpen()) return;
    if (this.opBalance()) this.opBalance.set(null);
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

  toggleExpand(id: string): void {
    this.expandedId.update((cur) => (cur === id ? null : id));
  }

  reload(targetPage = 1): void {
    const branch = this.tenant.activeBranch();
    if (!branch) return;
    this.page.set(targetPage);
    this.loading.set(true);
    this.errorMsg.set('');
    const seq = ++this.reqSeq;

    this.erp
      .getBalances({
        branch_id: branch.id,
        location_type: this.locType,
        search: this.search,
        low_stock: this.lowStockOnly ? 'true' : undefined,
        page: targetPage,
      })
      .pipe(catchError((err) => {
        if (seq === this.reqSeq) this.errorMsg.set(parseApiError(err, 'Не удалось загрузить остатки.', 'Нет связи с сервером.').message);
        return of(null);
      }))
      .subscribe((r) => {
        if (seq !== this.reqSeq) return;
        if (r) {
          this.balances.set(r.results);
          this.totalCount.set(r.count);
        }
        this.loading.set(false);
      });
    this.erp.getBatches({ branch_id: branch.id, only_available: 'true' }).subscribe({
      next: (r) => { if (seq === this.reqSeq) this.batches.set(r.results); },
    });
    this.erp.getReservations(branch.id).subscribe({
      next: (r) => { if (seq === this.reqSeq) this.reservations.set(r); },
    });
  }

  openQuickOp(b: StockBalance, mode: 'issue' | 'reserve'): void {
    this.opBalance.set(b);
    this.opMode.set(mode);
    this.opQty = '1';
    this.opNotes = '';
    this.opError.set('');
  }

  submitQuickOp(): void {
    const b = this.opBalance();
    if (!b) return;
    const norm = String(this.opQty).trim().replace(',', '.');
    if (!norm || compareDecimal(norm, '0') <= 0) {
      this.opError.set(this.i18n.currentLang() === 'en' ? 'Enter a quantity greater than zero.' : 'Введите количество больше нуля.');
      return;
    }
    if (compareDecimal(norm, b.available_qty) > 0) {
      this.opError.set(this.i18n.currentLang() === 'en' ? 'Quantity exceeds available stock.' : 'Количество превышает доступный остаток.');
      return;
    }
    this.opError.set('');
    if (this.opMode() === 'issue') {
      this.issueConfirmOpen.set(true);
    } else {
      this.executeQuickOp();
    }
  }

  executeQuickOp(): void {
    const b = this.opBalance();
    if (!b || this.submitting()) return;
    this.submitting.set(true);
    const norm = String(this.opQty).trim().replace(',', '.');
    const payload = { warehouse: b.warehouse, location: b.location, variant: b.variant, qty: norm, notes: this.opNotes };
    const req = this.opMode() === 'issue' ? this.erp.directIssue(payload) : this.erp.createReservation(payload);
    req.subscribe({
      next: () => {
        this.submitting.set(false);
        this.issueConfirmOpen.set(false);
        this.opBalance.set(null);
        this.flash(this.i18n.currentLang() === 'en' ? 'Operation completed.' : 'Операция выполнена.');
        this.reload(this.page());
      },
      error: (err) => {
        this.submitting.set(false);
        this.issueConfirmOpen.set(false);
        this.opError.set(parseApiError(err, 'Ошибка операции.', 'Нет связи с сервером.').message);
      },
    });
  }

  release(id: string): void {
    this.erp.releaseReservation(id).subscribe({
      next: () => this.reload(this.page()),
      error: (err) => this.errorMsg.set(parseApiError(err, 'Ошибка снятия резерва.', 'Нет связи с сервером.').message),
    });
  }

  rebuild(): void {
    if (this.rebuilding()) return;
    this.rebuilding.set(true);
    this.erp.rebuildBalances().subscribe({
      next: (r) => {
        this.rebuilding.set(false);
        this.flash(`Пересчитано: ${r.rebuilt_balances}`);
        this.reload(this.page());
      },
      error: (err) => {
        this.rebuilding.set(false);
        this.errorMsg.set(parseApiError(err, 'Ошибка пересчёта.', 'Нет связи с сервером.').message);
      },
    });
  }

  private flash(msg: string): void {
    this.toastMsg.set(msg);
    setTimeout(() => this.toastMsg.set(''), 3000);
  }
}
