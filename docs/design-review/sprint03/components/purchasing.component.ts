import { DatePipe, DecimalPipe } from '@angular/common';
import { Component, effect, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { ActivatedRoute } from '@angular/router';
import { LucidePlus, LucideSearch, LucideX } from '@lucide/angular';
import { TranslatePipe } from '@ngx-translate/core';
import { Observable } from 'rxjs';

import { ErpApiService } from '../../core/erp-api.service';
import { PriceHistoryItem, ProductListItem, PurchaseOrder, Supplier } from '../../core/erp.models';
import { TenantService } from '../../core/tenant.service';

type PurchTab = 'suppliers' | 'orders' | 'history';

@Component({
  selector: 'mise-purchasing',
  standalone: true,
  imports: [FormsModule, DatePipe, DecimalPipe, TranslatePipe, LucidePlus, LucideSearch, LucideX],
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
          @case ('suppliers') {
            <div class="erp-toolbar">
              <div class="erp-filters">
                <div class="erp-search">
                  <svg lucideSearch [size]="14"></svg>
                  <input class="mise-input" placeholder="Search supplier..." [(ngModel)]="search" (keyup.enter)="reload()" />
                </div>
              </div>
              <span class="mono muted">{{ suppliers().length }}</span>
            </div>
            <div class="mise-table-wrap">
              <table class="erp-table" data-testid="suppliers-table">
                <thead>
                  <tr>
                    <th>{{ 'PURCH.COL_SUPPLIER' | translate }}</th>
                    <th>Email / Phone</th>
                    <th class="num">{{ 'PURCH.COL_TERMS' | translate }}</th>
                    <th class="num">{{ 'PURCH.COL_ORDERS' | translate }}</th>
                    <th class="num">{{ 'PURCH.COL_RECEIPTS' | translate }}</th>
                  </tr>
                </thead>
                <tbody>
                  @for (s of suppliers(); track s.id) {
                    <tr>
                      <td><strong>{{ s.name }}</strong><span class="sub mono">{{ s.code }}</span></td>
                      <td>{{ s.email || '—' }}<span class="sub mono">{{ s.phone }}</span></td>
                      <td class="num">{{ s.payment_terms_days }}</td>
                      <td class="num">{{ s.orders_count }}</td>
                      <td class="num">{{ s.receipts_count }}</td>
                    </tr>
                  }
                </tbody>
              </table>
            </div>
          }

          @case ('orders') {
            <div class="mise-table-wrap">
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
                    <tr>
                      <td class="mono"><strong>{{ po.number }}</strong><span class="sub">{{ po.created_at | date: 'dd.MM.yy' }}</span></td>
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
                      @if (canViewCost()) { <td class="num">{{ po.subtotal_amount | number: '1.2-2' }} ₼</td> }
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
          }

          @case ('history') {
            @if (!canViewCost()) {
              <div class="erp-empty"><p>{{ 'PURCH.COST_RESTRICTED' | translate }}</p></div>
            } @else {
              <div class="mise-table-wrap">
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
                      <tr>
                        <td class="mono muted">{{ h.received_at | date: 'dd.MM.yy' }}</td>
                        <td class="mono">{{ h.receipt_number }}<span class="sub">{{ h.batch_number }}</span></td>
                        <td>{{ h.supplier_name }}</td>
                        <td><strong>{{ h.product_name }}</strong><span class="sub mono">{{ h.variant_sku }}</span></td>
                        <td class="num">{{ h.qty | number: '1.0-4' }}</td>
                        <td class="num"><strong>{{ h.unit_cost | number: '1.2-2' }} ₼</strong></td>
                        <td class="num muted">{{ h.line_total | number: '1.2-2' }} ₼</td>
                      </tr>
                    }
                  </tbody>
                </table>
              </div>
            }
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
            @if (tab() === 'suppliers') {
              <div class="erp-form-grid">
                <div><label class="mise-label">{{ 'COMMON.CODE' | translate }}</label><input class="mise-input mono" [(ngModel)]="supForm.code" /></div>
                <div><label class="mise-label">{{ 'CATALOG.FIELD_NAME' | translate }}</label><input class="mise-input" [(ngModel)]="supForm.name" /></div>
                <div><label class="mise-label">Email</label><input class="mise-input" [(ngModel)]="supForm.email" /></div>
                <div><label class="mise-label">Phone</label><input class="mise-input" [(ngModel)]="supForm.phone" /></div>
                <div><label class="mise-label">{{ 'PURCH.COL_TERMS' | translate }}</label><input type="number" class="mise-input" [(ngModel)]="supForm.payment_terms_days" /></div>
              </div>
            } @else if (tab() === 'orders') {
              <div class="erp-form-grid">
                <div><label class="mise-label">{{ 'PURCH.COL_SUPPLIER' | translate }}</label><select class="mise-select" [(ngModel)]="poForm.supplier">@for (s of suppliers(); track s.id) { <option [value]="s.id">{{ s.name }}</option> }</select></div>
                <div><label class="mise-label">Warehouse</label><select class="mise-select" [(ngModel)]="poForm.warehouse">@for (w of tenant.activeBranch()?.warehouses || []; track w.id) { <option [value]="w.id">{{ w.name }}</option> }</select></div>
                <div class="full"><label class="mise-label">{{ 'CATALOG.COL_PRODUCT' | translate }}</label><select class="mise-select" [(ngModel)]="poForm.variant">@for (p of productOptions(); track p.id) { <option [value]="p.default_variant_id">{{ p.sku }} — {{ p.name }}</option> }</select></div>
                <div><label class="mise-label">{{ 'PURCH.COL_ORDERED' | translate }}</label><input type="number" class="mise-input mono" [(ngModel)]="poForm.ordered_qty" /></div>
                <div><label class="mise-label">{{ 'PURCH.COL_UNIT_COST' | translate }}</label><input type="number" step="0.01" class="mise-input mono" [(ngModel)]="poForm.unit_price" /></div>
              </div>
            }
          </div>
          <div class="erp-drawer-foot">
            <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="drawerOpen.set(false)">{{ 'COMMON.CANCEL' | translate }}</button>
            <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" (click)="save()">{{ 'COMMON.SAVE' | translate }}</button>
          </div>
        </div>
      </div>
    }

    @if (receivingPo(); as po) {
      <div class="erp-drawer-backdrop" (click)="receivingPo.set(null)">
        <div class="erp-drawer" (click)="$event.stopPropagation()">
          <div class="erp-drawer-head">
            <h2>{{ 'PURCH.RECEIVE_PO' | translate }} — {{ po.number }}</h2>
            <button type="button" class="mise-btn mise-btn-ghost erp-btn-sm" (click)="receivingPo.set(null)"><svg lucideX [size]="16"></svg></button>
          </div>
          <div class="erp-drawer-body">
            <p class="muted">{{ 'PURCH.PARTIAL_NOTE' | translate }}</p>
            @for (line of receiveDraft; track line.pol_id) {
              <div class="rec-row">
                <div><strong>{{ line.sku }}</strong><span class="sub">{{ 'PURCH.COL_REMAINING' | translate }}: {{ line.remaining }}</span></div>
                <input type="number" step="1" class="erp-input-sm mono" style="width:90px" [(ngModel)]="line.qty" />
              </div>
            }
          </div>
          <div class="erp-drawer-foot">
            <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="receivingPo.set(null)">{{ 'COMMON.CANCEL' | translate }}</button>
            <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" (click)="submitReceive(po)">{{ 'INV.ACTION_POST' | translate }}</button>
          </div>
        </div>
      </div>
    }
  `,
  styles: `.muted { color: var(--text-muted); } .rec-row { display:flex;justify-content:space-between;align-items:center;padding:8px 10px;border:1px solid var(--border-subtle);border-radius:6px;background:var(--bg-canvas); } .rec-row .sub { display:block;font-size:11px;color:var(--text-muted); }`,
})
export class PurchasingComponent {
  private readonly route = inject(ActivatedRoute);
  private readonly erp = inject(ErpApiService);
  readonly tenant = inject(TenantService);

  readonly tab = signal<PurchTab>('suppliers');
  readonly drawerOpen = signal(false);
  readonly toastMsg = signal('');
  readonly errorMsg = signal('');

  readonly suppliers = signal<Supplier[]>([]);
  readonly orders = signal<PurchaseOrder[]>([]);
  readonly history = signal<PriceHistoryItem[]>([]);
  readonly productOptions = signal<ProductListItem[]>([]);
  readonly receivingPo = signal<PurchaseOrder | null>(null);

  search = '';
  supForm = { code: '', name: '', email: '', phone: '', payment_terms_days: 14 };
  poForm = { supplier: '', warehouse: '', variant: '', ordered_qty: '10', unit_price: '0' };
  receiveDraft: Array<{ pol_id: string; variant: string; sku: string; remaining: string; qty: string; unit_cost: string }> = [];

  constructor() {
    this.route.data.subscribe((d) => {
      this.tab.set((d['tab'] as PurchTab) || 'suppliers');
      this.reload();
    });
    effect(() => {
      const company = this.tenant.activeCompany();
      if (!company) return;
      this.poForm.warehouse = this.tenant.activeBranch()?.warehouses[0]?.id ?? '';
      this.reload();
    });
  }

  canViewCost(): boolean {
    return this.tenant.hasPermission('finance.view_cost');
  }

  reload(): void {
    const company = this.tenant.activeCompany();
    const branch = this.tenant.activeBranch();
    if (!company || !branch) return;
    this.erp.getSuppliers(company.id, this.search).subscribe({ next: (s) => { this.suppliers.set(s); if (!this.poForm.supplier && s.length) this.poForm.supplier = s[0].id; } });
    this.erp.getPurchaseOrders({ company_id: company.id, branch_id: branch.id }).subscribe({ next: (r) => this.orders.set(r.results) });
    this.erp.getProducts({ company_id: company.id, page_size: 50 }).subscribe({ next: (r) => { this.productOptions.set(r.results.filter((p) => p.default_variant_id)); if (!this.poForm.variant && r.results[0]?.default_variant_id) this.poForm.variant = r.results[0].default_variant_id; } });
    if (this.canViewCost()) {
      this.erp.getPriceHistory({ company_id: company.id }).subscribe({ next: (r) => this.history.set(r.results) });
    }
  }

  poProgress(po: PurchaseOrder): string {
    const ord = po.lines.reduce((acc, l) => acc + Number(l.ordered_qty), 0);
    const rec = po.lines.reduce((acc, l) => acc + Number(l.received_qty), 0);
    return `${rec} / ${ord}`;
  }

  openReceive(po: PurchaseOrder): void {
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
    const lines = this.receiveDraft
      .filter((l) => Number(l.qty) > 0)
      .map((l) => ({ purchase_order_line: l.pol_id, variant: l.variant, qty: l.qty, unit_cost: l.unit_cost }));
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
          this.receivingPo.set(null);
          this.flash('Приёмка проведена.');
          this.reload();
        },
        error: (e) => this.errorMsg.set(e?.error?.detail || 'Ошибка приёмки.'),
      });
  }

  save(): void {
    const company = this.tenant.activeCompany();
    if (!company) return;
    const req: Observable<unknown> =
      this.tab() === 'suppliers'
        ? this.erp.createSupplier({ company: company.id, ...this.supForm })
        : this.erp.createPurchaseOrder({
            warehouse: this.poForm.warehouse,
            supplier: this.poForm.supplier,
            lines: [{ variant: this.poForm.variant, ordered_qty: this.poForm.ordered_qty, unit_price: this.poForm.unit_price }],
          });
    req.subscribe({
      next: () => {
        this.drawerOpen.set(false);
        this.flash('Сохранено.');
        this.reload();
      },
      error: (e: { error?: { detail?: string } }) => this.errorMsg.set(e?.error?.detail || 'Ошибка сохранения.'),
    });
  }

  private flash(msg: string): void {
    this.toastMsg.set(msg);
    setTimeout(() => this.toastMsg.set(''), 2500);
  }
}
