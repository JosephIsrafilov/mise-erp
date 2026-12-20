import { DatePipe, DecimalPipe } from '@angular/common';
import { Component, effect, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { ActivatedRoute } from '@angular/router';
import { LucidePlus, LucideSearch, LucideX } from '@lucide/angular';
import { TranslatePipe } from '@ngx-translate/core';
import { Observable } from 'rxjs';

import { ErpApiService } from '../../core/erp-api.service';
import {
  GoodsReceipt,
  InventoryCount,
  StockAdjustment,
  StockMovement,
  StockTransfer,
} from '../../core/erp.models';
import { TenantService } from '../../core/tenant.service';

type OpsTab = 'movements' | 'receipts' | 'transfers' | 'adjustments' | 'counts';

@Component({
  selector: 'mise-inventory-ops',
  standalone: true,
  imports: [FormsModule, DatePipe, DecimalPipe, TranslatePipe, LucidePlus, LucideSearch, LucideX],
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
          <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" (click)="drawerOpen.set(true)">
            <svg lucidePlus [size]="15"></svg>
            {{ 'COMMON.CREATE' | translate }}
          </button>
        }
      </div>

      @if (toastMsg()) { <div class="mise-alert mise-alert-success">{{ toastMsg() }}</div> }
      @if (errorMsg()) { <div class="mise-alert mise-alert-danger">{{ errorMsg() }}</div> }

      <section class="erp-panel">
        @switch (tab()) {
          @case ('movements') {
            <div class="erp-toolbar">
              <div class="erp-filters">
                <div class="erp-search">
                  <svg lucideSearch [size]="14"></svg>
                  <input class="mise-input" [placeholder]="'CATALOG.SEARCH_PLACEHOLDER' | translate" [(ngModel)]="search" (keyup.enter)="reload()" />
                </div>
                <select class="erp-select-sm" [(ngModel)]="movType" (change)="reload()">
                  <option value="">{{ 'INV.ALL_MOV_TYPES' | translate }}</option>
                  @for (mt of movTypes; track mt) {
                    <option [value]="mt">{{ 'MOV.' + mt | translate }}</option>
                  }
                </select>
              </div>
              <span class="mono muted">{{ movements().length }}</span>
            </div>
            <div class="mise-table-wrap">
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
                    <tr>
                      <td class="mono muted">{{ m.posted_at | date: 'dd.MM.yy HH:mm' }}</td>
                      <td><strong>{{ m.product_name }}</strong><span class="sub mono">{{ m.variant_sku }} · {{ m.reference_code }}</span></td>
                      <td><span class="mise-badge" [class.mise-badge-teal]="m.direction === 'in'" [class.mise-badge-warm]="m.direction === 'out'">{{ 'MOV.' + m.movement_type | translate }}</span></td>
                      <td>{{ m.warehouse_name }} · {{ m.location_code }}</td>
                      <td class="mono muted">
                        @for (a of m.batch_allocations; track a.id) {
                          <div>{{ a.batch_number }} ({{ a.qty | number: '1.0-4' }})</div>
                        }
                      </td>
                      <td class="num"><strong>{{ m.direction === 'in' ? '+' : '−' }}{{ m.qty | number: '1.0-4' }}</strong></td>
                      @if (canViewCost()) {
                        <td class="num muted">{{ m.unit_cost | number: '1.2-2' }} ₼</td>
                        <td class="num">{{ m.total_cost | number: '1.2-2' }} ₼</td>
                      }
                    </tr>
                  }
                </tbody>
              </table>
            </div>
          }

          @case ('receipts') {
            <div class="mise-table-wrap">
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
                      <td class="mono muted">{{ r.po_number || '—' }}</td>
                      <td><span class="mise-badge" [class.mise-badge-teal]="r.status === 'posted'" [class.mise-badge-neutral]="r.status !== 'posted'">{{ 'STATUS.' + r.status | translate }}</span></td>
                      <td class="num muted">{{ r.received_at | date: 'dd.MM.yy' }}</td>
                      @if (canViewCost()) { <td class="num">{{ r.total_amount | number: '1.2-2' }} ₼</td> }
                    </tr>
                  }
                </tbody>
              </table>
            </div>
          }

          @case ('transfers') {
            <div class="mise-table-wrap">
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
                    <tr>
                      <td class="mono"><strong>{{ t.number }}</strong><span class="sub">{{ t.notes }}</span></td>
                      <td>{{ t.source_warehouse_name }} → {{ t.dest_warehouse_name }}</td>
                      <td><span class="mise-badge" [class.mise-badge-teal]="t.status === 'posted'" [class.mise-badge-warm]="t.status === 'in_transit'" [class.mise-badge-neutral]="t.status === 'draft'">{{ 'STATUS.' + t.status | translate }}</span></td>
                      <td class="num muted">{{ t.created_at | date: 'dd.MM.yy' }}</td>
                      <td>
                        @if (t.status === 'draft' && tenant.hasPermission('inventory.manage')) {
                          <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" (click)="postTransfer(t.id)">{{ 'INV.ACTION_POST' | translate }}</button>
                        }
                        @if (t.status === 'in_transit' && tenant.hasPermission('inventory.manage')) {
                          <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" (click)="receiveTransfer(t.id)">{{ 'INV.ACTION_RECEIVE_TRANSIT' | translate }}</button>
                        }
                      </td>
                    </tr>
                  }
                </tbody>
              </table>
            </div>
          }

          @case ('adjustments') {
            <div class="mise-table-wrap">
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
                    <tr>
                      <td class="mono"><strong>{{ a.number }}</strong><span class="sub">{{ a.notes }}</span></td>
                      <td><span class="mise-badge mise-badge-warm">{{ 'ADJ.' + a.reason | translate }}</span></td>
                      <td>{{ a.warehouse_name }} · {{ a.location_code }}</td>
                      <td><span class="mise-badge" [class.mise-badge-teal]="a.status === 'posted'" [class.mise-badge-neutral]="a.status === 'draft'">{{ 'STATUS.' + a.status | translate }}</span></td>
                      @if (canViewCost()) { <td class="num">{{ a.total_cost | number: '1.2-2' }} ₼</td> }
                      <td>
                        @if (a.status === 'draft' && tenant.hasPermission('inventory.manage')) {
                          <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" (click)="postAdjustment(a.id)">{{ 'INV.ACTION_POST' | translate }}</button>
                        }
                      </td>
                    </tr>
                  }
                </tbody>
              </table>
            </div>
          }

          @case ('counts') {
            <div class="mise-table-wrap">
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
                    <tr>
                      <td class="mono"><strong>{{ c.number }}</strong><span class="sub">{{ c.notes }}</span></td>
                      <td>{{ c.warehouse_name }} · {{ c.location_code }}</td>
                      <td><span class="mise-badge" [class.mise-badge-teal]="c.status === 'posted'" [class.mise-badge-neutral]="c.status === 'draft'">{{ 'STATUS.' + c.status | translate }}</span></td>
                      <td class="num">{{ c.lines[0]?.system_qty || '0' }} / {{ c.lines[0]?.counted_qty || '0' }}</td>
                      <td class="num">{{ c.lines[0]?.variance_qty || '0' }}</td>
                      <td>
                        @if (c.status === 'draft' && tenant.hasPermission('inventory.manage')) {
                          <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" (click)="postCount(c.id)">{{ 'INV.ACTION_POST' | translate }}</button>
                        }
                      </td>
                    </tr>
                  }
                </tbody>
              </table>
            </div>
          }
        }
      </section>
    </div>

    @if (drawerOpen()) {
      <div class="erp-drawer-backdrop" (click)="drawerOpen.set(false)">
        <div class="erp-drawer" (click)="$event.stopPropagation()">
          <div class="erp-drawer-head">
            <h2>{{ 'COMMON.CREATE' | translate }}</h2>
            <button type="button" class="mise-btn mise-btn-ghost erp-btn-sm" (click)="drawerOpen.set(false)"><svg lucideX [size]="16"></svg></button>
          </div>
          <div class="erp-drawer-body">
            @if (tab() === 'transfers') {
              <div class="erp-form-grid">
                <div><label class="mise-label">Source Warehouse</label><select class="mise-select" [(ngModel)]="trfForm.source_warehouse">@for (w of tenant.activeBranch()?.warehouses || []; track w.id) { <option [value]="w.id">{{ w.name }}</option> }</select></div>
                <div><label class="mise-label">Dest Warehouse</label><select class="mise-select" [(ngModel)]="trfForm.dest_warehouse">@for (w of companyWarehouses(); track w.id) { <option [value]="w.id">{{ w.name }}</option> }</select></div>
                <div class="full"><label class="mise-label">SKU / Variant ID</label><input class="mise-input mono" [(ngModel)]="trfForm.variant" placeholder="Variant UUID" /></div>
                <div><label class="mise-label">{{ 'COMMON.QTY' | translate }}</label><input type="number" class="mise-input mono" [(ngModel)]="trfForm.qty" /></div>
                <label style="display:flex;align-items:center;gap:8px;margin-top:20px;"><input type="checkbox" [(ngModel)]="trfForm.use_in_transit" /> {{ 'INV.USE_TRANSIT' | translate }}</label>
                <div class="full"><label class="mise-label">{{ 'COMMON.NOTES' | translate }}</label><input class="mise-input" [(ngModel)]="trfForm.notes" /></div>
              </div>
            } @else if (tab() === 'adjustments') {
              <div class="erp-form-grid">
                <div><label class="mise-label">Warehouse</label><select class="mise-select" [(ngModel)]="adjForm.warehouse">@for (w of tenant.activeBranch()?.warehouses || []; track w.id) { <option [value]="w.id">{{ w.name }}</option> }</select></div>
                <div><label class="mise-label">{{ 'INV.COL_REASON' | translate }}</label><select class="mise-select" [(ngModel)]="adjForm.reason">@for (r of adjReasons; track r) { <option [value]="r">{{ 'ADJ.' + r | translate }}</option> }</select></div>
                <div class="full"><label class="mise-label">Variant ID</label><input class="mise-input mono" [(ngModel)]="adjForm.variant" /></div>
                <div><label class="mise-label">{{ 'COMMON.QTY' | translate }}</label><input type="number" class="mise-input mono" [(ngModel)]="adjForm.qty" /></div>
                <div class="full"><label class="mise-label">{{ 'COMMON.NOTES' | translate }}</label><input class="mise-input" [(ngModel)]="adjForm.notes" /></div>
              </div>
            } @else if (tab() === 'counts') {
              <div class="erp-form-grid">
                <div><label class="mise-label">Warehouse</label><select class="mise-select" [(ngModel)]="cntForm.warehouse">@for (w of tenant.activeBranch()?.warehouses || []; track w.id) { <option [value]="w.id">{{ w.name }}</option> }</select></div>
                <div><label class="mise-label">{{ 'INV.COL_CNT_QTY' | translate }}</label><input type="number" class="mise-input mono" [(ngModel)]="cntForm.counted_qty" /></div>
                <div class="full"><label class="mise-label">Variant ID</label><input class="mise-input mono" [(ngModel)]="cntForm.variant" /></div>
                <div class="full"><label class="mise-label">{{ 'COMMON.NOTES' | translate }}</label><input class="mise-input" [(ngModel)]="cntForm.notes" /></div>
              </div>
            }
          </div>
          <div class="erp-drawer-foot">
            <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="drawerOpen.set(false)">{{ 'COMMON.CANCEL' | translate }}</button>
            <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" (click)="saveDoc()">{{ 'COMMON.SAVE' | translate }}</button>
          </div>
        </div>
      </div>
    }
  `,
  styles: `.muted { color: var(--text-muted); }`,
})
export class InventoryOpsComponent {
  private readonly route = inject(ActivatedRoute);
  private readonly erp = inject(ErpApiService);
  readonly tenant = inject(TenantService);

  readonly tab = signal<OpsTab>('movements');
  readonly drawerOpen = signal(false);
  readonly toastMsg = signal('');
  readonly errorMsg = signal('');

  readonly movements = signal<StockMovement[]>([]);
  readonly receipts = signal<GoodsReceipt[]>([]);
  readonly transfers = signal<StockTransfer[]>([]);
  readonly adjustments = signal<StockAdjustment[]>([]);
  readonly counts = signal<InventoryCount[]>([]);

  readonly movTypes = ['receipt', 'issue', 'transfer_out', 'transfer_in', 'adjustment_in', 'adjustment_out', 'damage_out', 'quarantine_in', 'quarantine_out', 'count_gain', 'count_loss'];
  readonly adjReasons = ['write_off', 'damage', 'quarantine', 'quarantine_release', 'correction_in', 'correction_out', 'opening_balance'];

  search = '';
  movType = '';
  trfForm = { source_warehouse: '', dest_warehouse: '', variant: '', qty: '1', use_in_transit: false, notes: '' };
  adjForm = { warehouse: '', reason: 'write_off', variant: '', qty: '1', notes: '' };
  cntForm = { warehouse: '', variant: '', counted_qty: '0', notes: '' };

  constructor() {
    this.route.data.subscribe((d) => {
      this.tab.set((d['tab'] as OpsTab) || 'movements');
      this.reload();
    });
    effect(() => {
      const branch = this.tenant.activeBranch();
      if (!branch) return;
      const whId = branch.warehouses[0]?.id ?? '';
      this.trfForm.source_warehouse = whId;
      this.trfForm.dest_warehouse = this.companyWarehouses()[1]?.id ?? whId;
      this.adjForm.warehouse = whId;
      this.cntForm.warehouse = whId;
      this.reload();
    });
  }

  companyWarehouses() {
    const compId = this.tenant.activeCompany()?.id;
    return this.tenant.branches().filter((b) => b.company === compId).flatMap((b) => b.warehouses);
  }

  canViewCost(): boolean {
    return this.tenant.hasPermission('finance.view_cost');
  }

  reload(): void {
    const branch = this.tenant.activeBranch();
    const company = this.tenant.activeCompany();
    if (!branch || !company) return;
    this.errorMsg.set('');
    this.erp.getMovements({ branch_id: branch.id, movement_type: this.movType, search: this.search, page_size: 40 }).subscribe({ next: (r) => this.movements.set(r.results) });
    if (this.tenant.hasPermission('purchasing.view')) {
      this.erp.getGoodsReceipts({ company_id: company.id, branch_id: branch.id }).subscribe({ next: (r) => this.receipts.set(r.results) });
    }
    this.erp.getTransfers(branch.id).subscribe({ next: (r) => this.transfers.set(r) });
    this.erp.getAdjustments(branch.id).subscribe({ next: (r) => this.adjustments.set(r) });
    this.erp.getCounts(branch.id).subscribe({ next: (r) => this.counts.set(r) });
  }

  saveDoc(): void {
    let req: Observable<unknown>;
    if (this.tab() === 'transfers') {
      req = this.erp.createTransfer({
        source_warehouse: this.trfForm.source_warehouse,
        dest_warehouse: this.trfForm.dest_warehouse,
        use_in_transit: this.trfForm.use_in_transit,
        notes: this.trfForm.notes,
        lines: [{ variant: this.trfForm.variant, qty: this.trfForm.qty }],
      });
    } else if (this.tab() === 'adjustments') {
      req = this.erp.createAdjustment({
        warehouse: this.adjForm.warehouse,
        reason: this.adjForm.reason,
        notes: this.adjForm.notes,
        lines: [{ variant: this.adjForm.variant, qty: this.adjForm.qty }],
      });
    } else {
      req = this.erp.createCount({
        warehouse: this.cntForm.warehouse,
        notes: this.cntForm.notes,
        lines: [{ variant: this.cntForm.variant, counted_qty: this.cntForm.counted_qty }],
      });
    }
    req.subscribe({
      next: () => {
        this.drawerOpen.set(false);
        this.flash('Документ создан.');
        this.reload();
      },
      error: (err: { error?: { detail?: string } }) => this.errorMsg.set(err?.error?.detail || 'Ошибка создания документа.'),
    });
  }

  postTransfer(id: string): void {
    this.erp.postTransfer(id).subscribe({ next: () => { this.flash('Перемещение проведено.'); this.reload(); }, error: (e) => this.errorMsg.set(e?.error?.detail || 'Ошибка') });
  }
  receiveTransfer(id: string): void {
    this.erp.receiveTransfer(id).subscribe({ next: () => { this.flash('Товар принят из транзита.'); this.reload(); }, error: (e) => this.errorMsg.set(e?.error?.detail || 'Ошибка') });
  }
  postAdjustment(id: string): void {
    this.erp.postAdjustment(id).subscribe({ next: () => { this.flash('Корректировка проведена.'); this.reload(); }, error: (e) => this.errorMsg.set(e?.error?.detail || 'Ошибка') });
  }
  postCount(id: string): void {
    this.erp.postCount(id).subscribe({ next: () => { this.flash('Инвентаризация проведена.'); this.reload(); }, error: (e) => this.errorMsg.set(e?.error?.detail || 'Ошибка') });
  }

  private flash(msg: string): void {
    this.toastMsg.set(msg);
    setTimeout(() => this.toastMsg.set(''), 2500);
  }
}
