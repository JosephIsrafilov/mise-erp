import { DatePipe, DecimalPipe } from '@angular/common';
import { Component, effect, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { ActivatedRoute } from '@angular/router';
import { LucideRefreshCw, LucideSearch, LucideWarehouse, LucideX } from '@lucide/angular';
import { TranslatePipe } from '@ngx-translate/core';

import { ErpApiService } from '../../core/erp-api.service';
import { StockBalance, StockBatch, StockReservation } from '../../core/erp.models';
import { TenantService } from '../../core/tenant.service';

@Component({
  selector: 'mise-inventory-balances',
  standalone: true,
  imports: [FormsModule, DatePipe, DecimalPipe, TranslatePipe, LucideWarehouse, LucideSearch, LucideRefreshCw, LucideX],
  template: `
    <div class="erp-page fade-in">
      <div class="erp-header">
        <div>
          <h1>{{ 'INV.BALANCES_TITLE' | translate }}</h1>
          <p>{{ 'INV.BALANCES_SUBTITLE' | translate }}</p>
        </div>
        <div class="erp-actions">
          @if (tenant.hasPermission('inventory.manage')) {
            <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="rebuild()">
              <svg lucideRefreshCw [size]="14"></svg>
              {{ 'INV.ACTION_REBUILD' | translate }}
            </button>
          }
        </div>
      </div>

      @if (toastMsg()) {
        <div class="mise-alert mise-alert-success">{{ toastMsg() }}</div>
      }
      @if (errorMsg()) {
        <div class="mise-alert mise-alert-danger">{{ errorMsg() }}</div>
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
                <svg lucideSearch [size]="14"></svg>
                <input class="mise-input" [placeholder]="'CATALOG.SEARCH_PLACEHOLDER' | translate" [(ngModel)]="search" (keyup.enter)="reload(1)" />
              </div>
              <select class="erp-select-sm" [(ngModel)]="locType" (change)="reload(1)">
                <option value="">{{ 'INV.ALL_LOCATIONS' | translate }}</option>
                <option value="main">{{ 'LOC_TYPES.main' | translate }}</option>
                <option value="quarantine">{{ 'LOC_TYPES.quarantine' | translate }}</option>
                <option value="damaged">{{ 'LOC_TYPES.damaged' | translate }}</option>
                <option value="in_transit">{{ 'LOC_TYPES.in_transit' | translate }}</option>
              </select>
              <label style="display:flex;align-items:center;gap:6px;font-size:12.5px;cursor:pointer;">
                <input type="checkbox" [(ngModel)]="lowStockOnly" (change)="reload(1)" />
                {{ 'INV.FILTER_LOW_STOCK' | translate }}
              </label>
            </div>
            <span class="mono muted">{{ totalCount() }}</span>
          </div>

          @if (loading()) {
            <div style="padding:16px;display:flex;flex-direction:column;gap:10px;">
              @for (i of [1,2,3,4,5]; track i) { <div class="erp-skeleton-row"></div> }
            </div>
          } @else if (balances().length === 0) {
            <div class="erp-empty"><svg lucideWarehouse [size]="28"></svg><h3>{{ 'INV.EMPTY_ROWS' | translate }}</h3></div>
          } @else {
            <div class="mise-table-wrap">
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
                    <tr>
                      <td>
                        <strong>{{ b.product_name }}</strong>
                        <span class="sub mono">{{ b.variant_sku }}</span>
                      </td>
                      <td>
                        {{ b.warehouse_name }}
                        <span class="sub"><span class="mise-badge mise-badge-neutral">{{ 'LOC_TYPES.' + b.location_type | translate }}</span></span>
                      </td>
                      <td class="num" [class.warn]="b.is_low_stock">{{ b.on_hand_qty | number: '1.0-4' }} {{ b.uom_symbol }}</td>
                      <td class="num muted">{{ b.reserved_qty | number: '1.0-4' }}</td>
                      <td class="num"><strong>{{ b.available_qty | number: '1.0-4' }}</strong></td>
                      @if (canViewCost()) {
                        <td class="num muted">{{ b.avg_unit_cost | number: '1.2-2' }} ₼</td>
                        <td class="num">{{ b.total_value | number: '1.2-2' }} ₼</td>
                      }
                      @if (tenant.hasPermission('inventory.manage')) {
                        <td>
                          <button type="button" class="mise-btn mise-btn-ghost erp-btn-sm" (click)="openQuickOp(b, 'issue')">{{ 'INV.ACTION_ISSUE' | translate }}</button>
                          <button type="button" class="mise-btn mise-btn-ghost erp-btn-sm" (click)="openQuickOp(b, 'reserve')">{{ 'INV.ACTION_RESERVE' | translate }}</button>
                        </td>
                      }
                    </tr>
                  }
                </tbody>
              </table>
            </div>
          }
        }

        @if (subTab() === 'batches') {
          <div class="mise-table-wrap">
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
                  <tr>
                    <td class="mono"><strong>{{ bt.batch_number }}</strong><span class="sub">{{ bt.received_at | date: 'dd.MM.yy' }}</span></td>
                    <td>{{ bt.product_name }}<span class="sub mono">{{ bt.variant_sku }}</span></td>
                    <td>{{ bt.warehouse_name }} · {{ bt.location_code }}</td>
                    <td class="mono muted">{{ bt.expiry_date || '—' }}</td>
                    <td class="num">{{ bt.remaining_qty | number: '1.0-4' }} / {{ bt.initial_qty | number: '1.0-4' }}</td>
                    @if (canViewCost()) {
                      <td class="num muted">{{ bt.unit_cost | number: '1.2-2' }} ₼</td>
                      <td class="num">{{ bt.remaining_value | number: '1.2-2' }} ₼</td>
                    }
                  </tr>
                }
              </tbody>
            </table>
          </div>
        }

        @if (subTab() === 'reservations') {
          <div class="mise-table-wrap">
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
                  <tr>
                    <td><strong>{{ r.product_name }}</strong><span class="sub mono">{{ r.variant_sku }}</span></td>
                    <td>{{ r.warehouse_name }} · {{ r.location_code }}</td>
                    <td class="num">{{ r.qty }}</td>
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
        }
      </section>
    </div>

    @if (opBalance(); as ob) {
      <div class="erp-drawer-backdrop" (click)="opBalance.set(null)">
        <div class="erp-drawer" (click)="$event.stopPropagation()">
          <div class="erp-drawer-head">
            <h2>{{ opMode() === 'issue' ? ('INV.ACTION_ISSUE' | translate) : ('INV.ACTION_RESERVE' | translate) }} — {{ ob.variant_sku }}</h2>
            <button type="button" class="mise-btn mise-btn-ghost erp-btn-sm" (click)="opBalance.set(null)"><svg lucideX [size]="16"></svg></button>
          </div>
          <div class="erp-drawer-body">
            <p class="muted">{{ ob.product_name }} · {{ ob.warehouse_name }} ({{ 'INV.COL_AVAILABLE' | translate }}: <strong class="mono">{{ ob.available_qty }}</strong>)</p>
            <div>
              <label class="mise-label">{{ 'COMMON.QTY' | translate }}</label>
              <input type="number" step="1" class="mise-input mono" [(ngModel)]="opQty" />
            </div>
            <div>
              <label class="mise-label">{{ 'COMMON.NOTES' | translate }}</label>
              <input class="mise-input" [(ngModel)]="opNotes" />
            </div>
          </div>
          <div class="erp-drawer-foot">
            <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="opBalance.set(null)">{{ 'COMMON.CANCEL' | translate }}</button>
            <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" (click)="submitQuickOp()">{{ 'COMMON.SAVE' | translate }}</button>
          </div>
        </div>
      </div>
    }
  `,
  styles: `.muted { color: var(--text-muted); } .warn { color: var(--accent-warm); font-weight: 700; }`,
})
export class InventoryBalancesComponent {
  private readonly erp = inject(ErpApiService);
  private readonly route = inject(ActivatedRoute);
  readonly tenant = inject(TenantService);

  readonly subTab = signal<'balances' | 'batches' | 'reservations'>('balances');
  readonly balances = signal<StockBalance[]>([]);
  readonly batches = signal<StockBatch[]>([]);
  readonly reservations = signal<StockReservation[]>([]);
  readonly totalCount = signal(0);
  readonly loading = signal(false);
  readonly toastMsg = signal('');
  readonly errorMsg = signal('');

  readonly opBalance = signal<StockBalance | null>(null);
  readonly opMode = signal<'issue' | 'reserve'>('issue');
  opQty = '1';
  opNotes = '';
  search = '';
  locType = '';
  lowStockOnly = false;

  constructor() {
    this.route.queryParamMap.subscribe((qp) => {
      this.lowStockOnly = qp.get('low_stock') === 'true';
      if (this.tenant.activeBranch()) this.reload(1);
    });
    effect(() => {
      const branch = this.tenant.activeBranch();
      if (!branch) return;
      this.reload(1);
    });
  }

  canViewCost(): boolean {
    return this.tenant.hasPermission('finance.view_cost');
  }

  reload(page = 1): void {
    const branch = this.tenant.activeBranch();
    if (!branch) return;
    this.loading.set(true);
    this.erp
      .getBalances({
        branch_id: branch.id,
        location_type: this.locType,
        search: this.search,
        low_stock: this.lowStockOnly ? 'true' : undefined,
        page,
      })
      .subscribe({
        next: (r) => {
          this.balances.set(r.results);
          this.totalCount.set(r.count);
          this.loading.set(false);
        },
        error: () => this.loading.set(false),
      });
    this.erp.getBatches({ branch_id: branch.id, only_available: 'true' }).subscribe({ next: (r) => this.batches.set(r.results) });
    this.erp.getReservations(branch.id).subscribe({ next: (r) => this.reservations.set(r) });
  }

  openQuickOp(b: StockBalance, mode: 'issue' | 'reserve'): void {
    this.opBalance.set(b);
    this.opMode.set(mode);
    this.opQty = '1';
    this.opNotes = '';
  }

  submitQuickOp(): void {
    const b = this.opBalance();
    if (!b) return;
    const payload = { warehouse: b.warehouse, location: b.location, variant: b.variant, qty: this.opQty, notes: this.opNotes };
    const req = this.opMode() === 'issue' ? this.erp.directIssue(payload) : this.erp.createReservation(payload);
    req.subscribe({
      next: () => {
        this.opBalance.set(null);
        this.toastMsg.set('Операция выполнена.');
        setTimeout(() => this.toastMsg.set(''), 2500);
        this.reload();
      },
      error: (err) => this.errorMsg.set(err?.error?.detail || 'Ошибка операции.'),
    });
  }

  release(id: string): void {
    this.erp.releaseReservation(id).subscribe({ next: () => this.reload() });
  }

  rebuild(): void {
    this.erp.rebuildBalances().subscribe({
      next: (r) => {
        this.toastMsg.set(`Пересчитано балансов: ${r.rebuilt_balances}`);
        setTimeout(() => this.toastMsg.set(''), 3000);
        this.reload();
      },
    });
  }
}
