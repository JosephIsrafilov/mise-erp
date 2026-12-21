import { DecimalPipe } from '@angular/common';
import { Component, effect, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import {
  LucideArchive,
  LucidePackage,
  LucidePlus,
  LucideSearch,
  LucideX,
} from '@lucide/angular';
import { TranslatePipe } from '@ngx-translate/core';

import { ErpApiService } from '../../core/erp-api.service';
import {
  AttributeDefinition,
  Brand,
  CatalogCategory,
  ProductDetail,
  ProductListItem,
  ProductType,
  UnitOfMeasure,
} from '../../core/erp.models';
import { I18nService } from '../../core/i18n.service';
import { TenantService } from '../../core/tenant.service';

@Component({
  selector: 'mise-catalog-products',
  standalone: true,
  imports: [
    FormsModule,
    DecimalPipe,
    TranslatePipe,
    LucidePackage,
    LucidePlus,
    LucideSearch,
    LucideArchive,
    LucideX,
  ],
  template: `
    <div class="erp-page fade-in">
      <div class="erp-header">
        <div>
          <h1>{{ 'CATALOG.PRODUCTS_TITLE' | translate }}</h1>
          <p>{{ 'CATALOG.PRODUCTS_SUBTITLE' | translate }}</p>
        </div>
        <div class="erp-actions">
          @if (tenant.hasPermission('catalog.manage')) {
            <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" (click)="openCreate()" data-testid="btn-new-product">
              <svg lucidePlus [size]="15"></svg>
              {{ 'CATALOG.NEW_PRODUCT' | translate }}
            </button>
          }
        </div>
      </div>

      @if (errorMsg()) {
        <div class="mise-alert mise-alert-danger">{{ errorMsg() }}</div>
      }
      @if (toastMsg()) {
        <div class="mise-alert mise-alert-success" data-testid="catalog-toast">{{ toastMsg() }}</div>
      }

      @if (selectedIds().length > 0 && tenant.hasPermission('catalog.manage')) {
        <div class="bulk-bar" data-testid="bulk-action-bar">
          <span><strong>{{ 'CATALOG.BULK_SELECTED' | translate }}:</strong> {{ selectedIds().length }}</span>
          <div class="bulk-controls">
            <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="bulkArchive(true)">
              <svg lucideArchive [size]="14"></svg>
              {{ 'CATALOG.BULK_ARCHIVE' | translate }}
            </button>
            <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="bulkArchive(false)">
              {{ 'CATALOG.BULK_UNARCHIVE' | translate }}
            </button>
            <input type="number" step="1" class="erp-input-sm" style="width:92px" [placeholder]="'CATALOG.BULK_PRICE_PCT' | translate" [(ngModel)]="bulkPricePct" />
            <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" (click)="bulkPriceAdjust()">
              {{ 'CATALOG.BULK_APPLY' | translate }}
            </button>
          </div>
        </div>
      }

      <section class="erp-panel">
        <div class="erp-toolbar">
          <div class="erp-filters">
            <div class="erp-search">
              <svg lucideSearch [size]="14"></svg>
              <input
                type="text"
                class="mise-input"
                [placeholder]="'CATALOG.SEARCH_PLACEHOLDER' | translate"
                [(ngModel)]="search"
                (keyup.enter)="reload(1)"
                (ngModelChange)="onSearchChange()"
                data-testid="catalog-search"
              />
            </div>

            <select class="erp-select-sm" [(ngModel)]="filterType" (change)="reload(1)" data-testid="catalog-filter-type">
              <option value="">{{ 'CATALOG.ALL_TYPES' | translate }}</option>
              @for (t of productTypes; track t) {
                <option [value]="t">{{ 'PTYPES.' + t | translate }}</option>
              }
            </select>

            <select class="erp-select-sm" [(ngModel)]="filterCategory" (change)="reload(1)">
              <option value="">{{ 'CATALOG.ALL_CATEGORIES' | translate }}</option>
              @for (c of categories(); track c.id) {
                <option [value]="c.id">{{ i18n.pick(c.name_i18n, c.code) }}</option>
              }
            </select>

            <select class="erp-select-sm" [(ngModel)]="filterBrand" (change)="reload(1)">
              <option value="">{{ 'CATALOG.ALL_BRANDS' | translate }}</option>
              @for (b of brands(); track b.id) {
                <option [value]="b.id">{{ b.name }}</option>
              }
            </select>

            <select class="erp-select-sm" [(ngModel)]="filterArchived" (change)="reload(1)">
              <option value="false">{{ 'CATALOG.FILTER_ACTIVE' | translate }}</option>
              <option value="true">{{ 'CATALOG.FILTER_ARCHIVED' | translate }}</option>
              <option value="all">{{ 'CATALOG.FILTER_ALL' | translate }}</option>
            </select>
          </div>
          <span class="total-chip mono">{{ 'COMMON.TOTAL' | translate }}: {{ totalCount() }}</span>
        </div>

        @if (loading()) {
          <div style="padding: 16px; display: flex; flex-direction: column; gap: 10px;">
            @for (i of [1,2,3,4,5,6]; track i) {
              <div class="erp-skeleton-row"></div>
            }
          </div>
        } @else if (products().length === 0) {
          <div class="erp-empty">
            <svg lucidePackage [size]="28"></svg>
            <h3>{{ 'CATALOG.EMPTY_PRODUCTS' | translate }}</h3>
            <p>{{ 'CATALOG.EMPTY_PRODUCTS_DESC' | translate }}</p>
          </div>
        } @else {
          <div class="mise-table-wrap">
            <table class="erp-table" data-testid="products-table">
              <thead>
                <tr>
                  @if (tenant.hasPermission('catalog.manage')) {
                    <th style="width: 34px;"><input type="checkbox" [checked]="allSelected()" (change)="toggleAll($event)" /></th>
                  }
                  <th class="sortable" (click)="toggleSort('name')">{{ 'CATALOG.COL_PRODUCT' | translate }}</th>
                  <th>{{ 'CATALOG.COL_TYPE' | translate }}</th>
                  <th>{{ 'CATALOG.COL_CATEGORY' | translate }}</th>
                  <th>{{ 'CATALOG.COL_BRAND' | translate }}</th>
                  @if (canViewCost()) {
                    <th class="num">{{ 'CATALOG.COL_PURCHASE' | translate }}</th>
                  }
                  <th class="num sortable" (click)="toggleSort('retail_price')">{{ 'CATALOG.COL_RETAIL' | translate }}</th>
                  <th class="num sortable" (click)="toggleSort('stock_on_hand')">{{ 'CATALOG.COL_STOCK' | translate }}</th>
                  <th class="num">{{ 'CATALOG.COL_VARIANTS' | translate }}</th>
                </tr>
              </thead>
              <tbody>
                @for (p of products(); track p.id) {
                  <tr class="clickable" (click)="openDetail(p.id)" [attr.data-testid]="'prod-row-' + p.sku">
                    @if (tenant.hasPermission('catalog.manage')) {
                      <td (click)="$event.stopPropagation()">
                        <input type="checkbox" [checked]="isSelected(p.id)" (change)="toggleOne(p.id, $event)" />
                      </td>
                    }
                    <td>
                      <strong>{{ p.name }}</strong>
                      @if (p.is_archived) {
                        <span class="mise-badge mise-badge-neutral" style="margin-left:6px">{{ 'STATUS.archived' | translate }}</span>
                      }
                      <span class="sub mono">{{ p.sku }}{{ p.primary_barcode ? ' · ' + p.primary_barcode : '' }}</span>
                    </td>
                    <td><span class="mise-badge" [class]="typeBadge(p.product_type)">{{ 'PTYPES.' + p.product_type | translate }}</span></td>
                    <td>{{ p.category_name_i18n ? i18n.pick(p.category_name_i18n, '') : '—' }}</td>
                    <td>{{ p.brand_name || '—' }}</td>
                    @if (canViewCost()) {
                      <td class="num muted">{{ p.purchase_price | number: '1.2-2' }} ₼</td>
                    }
                    <td class="num"><strong>{{ p.retail_price | number: '1.2-2' }} ₼</strong></td>
                    <td class="num" [class.low-stock]="p.track_inventory && p.stock_on_hand !== null && +p.min_stock_qty > 0 && +p.stock_on_hand < +p.min_stock_qty">
                      @if (p.track_inventory && p.stock_available !== null) {
                        {{ formatQty(p.stock_available) }} {{ p.base_uom_symbol }}
                        @if (p.stock_reserved && +p.stock_reserved > 0) {
                          <span class="sub muted">{{ formatQty(p.stock_on_hand || '0') }} / {{ formatQty(p.stock_reserved) }} res</span>
                        }
                      } @else {
                        <span class="muted">—</span>
                      }
                    </td>
                    <td class="num muted">{{ p.variants_count }}</td>
                  </tr>
                }
              </tbody>
            </table>
          </div>

          <div class="erp-pagination">
            <span>{{ 'COMMON.TOTAL' | translate }}: <strong class="mono">{{ totalCount() }}</strong></span>
            <div class="erp-actions">
              <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" [disabled]="page() <= 1" (click)="reload(page() - 1)">
                {{ 'COMMON.PREV' | translate }}
              </button>
              <span class="mono">{{ page() }} / {{ totalPages() }}</span>
              <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" [disabled]="page() >= totalPages()" (click)="reload(page() + 1)">
                {{ 'COMMON.NEXT' | translate }}
              </button>
            </div>
          </div>
        }
      </section>
    </div>

    @if (drawerOpen()) {
      <div class="erp-drawer-backdrop" (click)="closeDrawer()">
        <div class="erp-drawer" (click)="$event.stopPropagation()" data-testid="product-drawer">
          <div class="erp-drawer-head">
            <h2>{{ editingId() ? ('CATALOG.EDIT_PRODUCT' | translate) : ('CATALOG.NEW_PRODUCT' | translate) }}</h2>
            <button type="button" class="mise-btn mise-btn-ghost erp-btn-sm" (click)="closeDrawer()"><svg lucideX [size]="16"></svg></button>
          </div>
          <div class="erp-drawer-body">
            <div class="erp-form-grid">
              <div class="full">
                <label class="mise-label">{{ 'CATALOG.FIELD_NAME' | translate }}</label>
                <input class="mise-input" [(ngModel)]="form.name" data-testid="prod-form-name" />
              </div>
              <div>
                <label class="mise-label">{{ 'CATALOG.FIELD_SKU' | translate }}</label>
                <input class="mise-input mono" [(ngModel)]="form.sku" data-testid="prod-form-sku" />
              </div>
              <div>
                <label class="mise-label">{{ 'CATALOG.FIELD_TYPE' | translate }}</label>
                <select class="mise-select" [(ngModel)]="form.product_type">
                  @for (t of productTypes; track t) {
                    <option [value]="t">{{ 'PTYPES.' + t | translate }}</option>
                  }
                </select>
              </div>
              <div>
                <label class="mise-label">{{ 'CATALOG.FIELD_CATEGORY' | translate }}</label>
                <select class="mise-select" [(ngModel)]="form.category">
                  <option value="">—</option>
                  @for (c of categories(); track c.id) {
                    <option [value]="c.id">{{ i18n.pick(c.name_i18n, c.code) }}</option>
                  }
                </select>
              </div>
              <div>
                <label class="mise-label">{{ 'CATALOG.FIELD_BRAND' | translate }}</label>
                <select class="mise-select" [(ngModel)]="form.brand">
                  <option value="">—</option>
                  @for (b of brands(); track b.id) {
                    <option [value]="b.id">{{ b.name }}</option>
                  }
                </select>
              </div>
              <div>
                <label class="mise-label">{{ 'CATALOG.FIELD_UOM' | translate }}</label>
                <select class="mise-select" [(ngModel)]="form.base_uom">
                  @for (u of uoms(); track u.id) {
                    <option [value]="u.id">{{ i18n.pick(u.name_i18n, u.code) }} ({{ u.symbol }})</option>
                  }
                </select>
              </div>
              @if (canViewCost()) {
                <div>
                  <label class="mise-label">{{ 'CATALOG.FIELD_PURCHASE' | translate }} (AZN)</label>
                  <input type="number" step="0.01" class="mise-input mono" [(ngModel)]="form.purchase_price" />
                </div>
              }
              <div>
                <label class="mise-label">{{ 'CATALOG.FIELD_RETAIL' | translate }} (AZN)</label>
                <input type="number" step="0.01" class="mise-input mono" [(ngModel)]="form.retail_price" data-testid="prod-form-retail" />
              </div>
              <div>
                <label class="mise-label">{{ 'CATALOG.FIELD_MIN_PRICE' | translate }} (AZN)</label>
                <input type="number" step="0.01" class="mise-input mono" [(ngModel)]="form.min_price" />
              </div>
              <div>
                <label class="mise-label">{{ 'CATALOG.FIELD_MIN_STOCK' | translate }}</label>
                <input type="number" step="1" class="mise-input mono" [(ngModel)]="form.min_stock_qty" />
              </div>
              @if (!editingId()) {
                <div>
                  <label class="mise-label">{{ 'CATALOG.FIELD_BARCODE' | translate }}</label>
                  <input class="mise-input mono" [(ngModel)]="form.barcode" />
                </div>
              }
              <div class="full">
                <label class="mise-label">{{ 'CATALOG.FIELD_DESC' | translate }}</label>
                <textarea rows="2" class="mise-input" [(ngModel)]="form.description"></textarea>
              </div>
            </div>

            @if (activeDetail(); as d) {
              <div class="detail-section">
                <h3>{{ 'CATALOG.VARIANTS_SECTION' | translate }} ({{ d.variants.length }})</h3>
                <div class="mini-list">
                  @for (v of d.variants; track v.id) {
                    <div class="mini-row">
                      <div>
                        <strong>{{ v.name }}</strong>
                        <span class="sub mono">{{ v.sku }}
                          @for (av of v.attribute_values; track av.id) {
                            · {{ av.display_value }}
                          }
                        </span>
                      </div>
                      <span class="mono">{{ v.effective_retail_price | number: '1.2-2' }} ₼</span>
                    </div>
                  }
                </div>
                @if (tenant.hasPermission('catalog.manage')) {
                  <div class="inline-add">
                    <input class="erp-input-sm" placeholder="Variant name" [(ngModel)]="newVarName" />
                    <input class="erp-input-sm mono" placeholder="SKU" [(ngModel)]="newVarSku" />
                    <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="addVariant(d.id)">+</button>
                  </div>
                }
              </div>

              <div class="detail-section">
                <h3>{{ 'CATALOG.BARCODES_SECTION' | translate }} ({{ d.barcodes.length }})</h3>
                <div class="erp-chip-row">
                  @for (bc of d.barcodes; track bc.id) {
                    <span class="mise-badge mise-badge-neutral mono">{{ bc.code }}</span>
                  }
                </div>
                @if (tenant.hasPermission('catalog.manage')) {
                  <div class="inline-add">
                    <input class="erp-input-sm mono" placeholder="EAN-13 / Code128" [(ngModel)]="newBarcode" />
                    <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="addBarcode(d.id)">+</button>
                  </div>
                }
              </div>

              @if (d.attribute_values.length || attributes().length) {
                <div class="detail-section">
                  <h3>{{ 'CATALOG.ATTRS_SECTION' | translate }}</h3>
                  <div class="erp-chip-row">
                    @for (av of d.attribute_values; track av.id) {
                      <span class="mise-badge mise-badge-info">{{ i18n.pick(av.attribute_name_i18n, av.attribute_code) }}: {{ av.display_value }}</span>
                    }
                  </div>
                </div>
              }
            }
          </div>
          <div class="erp-drawer-foot">
            <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="closeDrawer()">{{ 'COMMON.CLOSE' | translate }}</button>
            @if (tenant.hasPermission('catalog.manage')) {
              <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" (click)="saveProduct()" [disabled]="saving()" data-testid="prod-form-save">
                {{ 'COMMON.SAVE' | translate }}
              </button>
            }
          </div>
        </div>
      </div>
    }
  `,
  styles: `
    .total-chip { font-size: 12px; color: var(--text-muted); font-weight: 600; }
    .muted { color: var(--text-muted); }
    .low-stock { color: var(--accent-warm); font-weight: 700; }
    .bulk-bar {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 12px;
      padding: 10px 14px;
      border-radius: var(--radius-md);
      background: var(--accent-primary-soft);
      border: 1px solid #b7e2d7;
      font-size: 13px;
      flex-wrap: wrap;
    }
    .bulk-controls { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
    .detail-section { border-top: 1px solid var(--border-subtle); padding-top: 12px; display: flex; flex-direction: column; gap: 8px; }
    .detail-section h3 { font-size: 13px; font-weight: 600; }
    .mini-list { display: flex; flex-direction: column; gap: 6px; }
    .mini-row { display: flex; justify-content: space-between; gap: 8px; padding: 7px 10px; border-radius: 6px; background: var(--bg-canvas); border: 1px solid var(--border-subtle); font-size: 12.5px; }
    .mini-row .sub { display: block; font-size: 11px; color: var(--text-muted); }
    .inline-add { display: flex; gap: 6px; align-items: center; }
    .inline-add input { flex: 1; }
  `,
})
export class CatalogProductsComponent {
  private readonly erp = inject(ErpApiService);
  readonly tenant = inject(TenantService);
  readonly i18n = inject(I18nService);

  readonly productTypes: ProductType[] = ['goods', 'service', 'ingredient', 'dish', 'semi_finished', 'bundle'];
  readonly products = signal<ProductListItem[]>([]);
  readonly totalCount = signal(0);
  readonly page = signal(1);
  readonly loading = signal(false);
  readonly saving = signal(false);
  readonly errorMsg = signal('');
  readonly toastMsg = signal('');

  readonly categories = signal<CatalogCategory[]>([]);
  readonly brands = signal<Brand[]>([]);
  readonly uoms = signal<UnitOfMeasure[]>([]);
  readonly attributes = signal<AttributeDefinition[]>([]);

  readonly selectedIds = signal<string[]>([]);
  readonly drawerOpen = signal(false);
  readonly editingId = signal<string | null>(null);
  readonly activeDetail = signal<ProductDetail | null>(null);

  search = '';
  filterType = '';
  filterCategory = '';
  filterBrand = '';
  filterArchived = 'false';
  ordering = 'name';
  bulkPricePct: number | null = null;
  newVarName = '';
  newVarSku = '';
  newBarcode = '';
  private searchTimer: ReturnType<typeof setTimeout> | null = null;

  form = this.blankForm();

  constructor() {
    effect(() => {
      const company = this.tenant.activeCompany();
      const branch = this.tenant.activeBranch();
      if (!company) return;
      this.selectedIds.set([]);
      this.loadRefs(company.id);
      void branch?.id;
      this.reload(1);
    });
  }

  canViewCost(): boolean {
    return this.tenant.hasPermission('finance.view_cost');
  }

  totalPages(): number {
    return Math.max(1, Math.ceil(this.totalCount() / 20));
  }

  private blankForm() {
    return {
      name: '',
      sku: '',
      product_type: 'goods' as ProductType,
      category: '',
      brand: '',
      base_uom: '',
      purchase_price: '0',
      retail_price: '0',
      min_price: '0',
      min_stock_qty: '0',
      barcode: '',
      description: '',
    };
  }

  private loadRefs(companyId: string): void {
    this.erp.getCategories(companyId).subscribe({ next: (d) => this.categories.set(d) });
    this.erp.getBrands(companyId).subscribe({ next: (d) => this.brands.set(d) });
    this.erp.getUoms(companyId).subscribe({ next: (d) => this.uoms.set(d) });
    this.erp.getAttributes(companyId).subscribe({ next: (d) => this.attributes.set(d) });
  }

  onSearchChange(): void {
    if (this.searchTimer) clearTimeout(this.searchTimer);
    this.searchTimer = setTimeout(() => this.reload(1), 250);
  }

  reload(targetPage = 1): void {
    const company = this.tenant.activeCompany();
    if (!company) return;
    this.page.set(targetPage);
    this.loading.set(true);
    this.errorMsg.set('');
    this.erp
      .getProducts({
        company_id: company.id,
        branch_id: this.tenant.activeBranch()?.id,
        search: this.search,
        product_type: this.filterType,
        category_id: this.filterCategory,
        brand_id: this.filterBrand,
        is_archived: this.filterArchived,
        ordering: this.ordering,
        page: targetPage,
      })
      .subscribe({
        next: (res) => {
          this.products.set(res.results);
          this.totalCount.set(res.count);
          this.loading.set(false);
        },
        error: () => {
          this.errorMsg.set('Ошибка загрузки каталога.');
          this.loading.set(false);
        },
      });
  }

  toggleSort(field: string): void {
    this.ordering = this.ordering === field ? `-${field}` : field;
    this.reload(1);
  }

  typeBadge(pt: ProductType): string {
    if (pt === 'service') return 'mise-badge-info';
    if (pt === 'dish' || pt === 'bundle') return 'mise-badge-warm';
    if (pt === 'ingredient' || pt === 'semi_finished') return 'mise-badge-neutral';
    return 'mise-badge-teal';
  }

  formatQty(v: string): string {
    const n = Number(v);
    return Number.isInteger(n) ? String(n) : n.toFixed(2);
  }

  isSelected(id: string): boolean {
    return this.selectedIds().includes(id);
  }

  allSelected(): boolean {
    const list = this.products();
    return list.length > 0 && list.every((p) => this.selectedIds().includes(p.id));
  }

  toggleOne(id: string, ev: Event): void {
    const checked = (ev.target as HTMLInputElement).checked;
    this.selectedIds.update((ids) => (checked ? [...ids, id] : ids.filter((x) => x !== id)));
  }

  toggleAll(ev: Event): void {
    const checked = (ev.target as HTMLInputElement).checked;
    this.selectedIds.set(checked ? this.products().map((p) => p.id) : []);
  }

  bulkArchive(archived: boolean): void {
    const company = this.tenant.activeCompany();
    if (!company) return;
    this.erp
      .bulkUpdateProducts({ company_id: company.id, product_ids: this.selectedIds(), is_archived: archived })
      .subscribe({
        next: (r) => {
          this.flash(`Обновлено позиций: ${r.updated_count}`);
          this.selectedIds.set([]);
          this.reload(this.page());
        },
        error: () => this.errorMsg.set('Ошибка массового обновления.'),
      });
  }

  bulkPriceAdjust(): void {
    const company = this.tenant.activeCompany();
    if (!company || this.bulkPricePct === null) return;
    this.erp
      .bulkUpdateProducts({
        company_id: company.id,
        product_ids: this.selectedIds(),
        retail_price_delta_percent: this.bulkPricePct,
      })
      .subscribe({
        next: (r) => {
          this.flash(`Цены обновлены: ${r.updated_count}`);
          this.selectedIds.set([]);
          this.bulkPricePct = null;
          this.reload(this.page());
        },
        error: () => this.errorMsg.set('Ошибка изменения цен.'),
      });
  }

  openCreate(): void {
    this.editingId.set(null);
    this.activeDetail.set(null);
    this.form = this.blankForm();
    this.form.base_uom = this.uoms()[0]?.id ?? '';
    this.drawerOpen.set(true);
  }

  openDetail(id: string): void {
    this.editingId.set(id);
    this.drawerOpen.set(true);
    this.erp.getProduct(id, this.tenant.activeBranch()?.id).subscribe({
      next: (d) => {
        this.activeDetail.set(d);
        this.form = {
          name: d.name,
          sku: d.sku,
          product_type: d.product_type,
          category: d.category ?? '',
          brand: d.brand ?? '',
          base_uom: d.base_uom,
          purchase_price: d.purchase_price ?? '0',
          retail_price: d.retail_price,
          min_price: d.min_price,
          min_stock_qty: d.min_stock_qty,
          barcode: '',
          description: d.description,
        };
      },
    });
  }

  closeDrawer(): void {
    this.drawerOpen.set(false);
  }

  saveProduct(): void {
    const company = this.tenant.activeCompany();
    if (!company) return;
    this.saving.set(true);
    const payload: Record<string, unknown> = {
      company: company.id,
      name: this.form.name,
      sku: this.form.sku,
      product_type: this.form.product_type,
      category: this.form.category || null,
      brand: this.form.brand || null,
      base_uom: this.form.base_uom,
      retail_price: this.form.retail_price || '0',
      min_price: this.form.min_price || '0',
      min_stock_qty: this.form.min_stock_qty || '0',
      description: this.form.description,
    };
    if (this.canViewCost()) payload['purchase_price'] = this.form.purchase_price || '0';
    if (!this.editingId() && this.form.barcode) payload['barcode'] = this.form.barcode;

    const req = this.editingId()
      ? this.erp.updateProduct(this.editingId()!, payload)
      : this.erp.createProduct(payload);

    req.subscribe({
      next: () => {
        this.saving.set(false);
        this.drawerOpen.set(false);
        this.flash('Сохранено в PostgreSQL.');
        this.reload(this.page());
      },
      error: (err) => {
        this.saving.set(false);
        this.errorMsg.set(err?.error?.detail || 'Ошибка сохранения товара.');
      },
    });
  }

  addVariant(productId: string): void {
    if (!this.newVarName || !this.newVarSku) return;
    this.erp.addVariant(productId, { name: this.newVarName, sku: this.newVarSku }).subscribe({
      next: () => {
        this.newVarName = '';
        this.newVarSku = '';
        this.openDetail(productId);
        this.reload(this.page());
      },
    });
  }

  addBarcode(productId: string): void {
    if (!this.newBarcode) return;
    this.erp.addBarcode(productId, { code: this.newBarcode, barcode_type: 'ean13' }).subscribe({
      next: () => {
        this.newBarcode = '';
        this.openDetail(productId);
      },
    });
  }

  private flash(msg: string): void {
    this.toastMsg.set(msg);
    setTimeout(() => this.toastMsg.set(''), 3000);
  }
}
