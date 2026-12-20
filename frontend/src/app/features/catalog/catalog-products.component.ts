import {
  Component,
  HostListener,
  OnDestroy,
  computed,
  effect,
  inject,
  signal,
} from '@angular/core';
import { FormsModule } from '@angular/forms';
import {
  LucideArchive,
  LucideColumns3,
  LucidePackage,
  LucidePlus,
  LucideSearch,
  LucideSlidersHorizontal,
  LucideTriangleAlert,
  LucideX,
} from '@lucide/angular';
import { TranslatePipe } from '@ngx-translate/core';
import { Subject, Subscription, catchError, of, switchMap } from 'rxjs';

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
import { formatMoney, formatQty, parseApiError } from '../../core/format';
import { I18nService } from '../../core/i18n.service';
import { TenantService } from '../../core/tenant.service';

@Component({
  selector: 'mise-catalog-products',
  standalone: true,
  imports: [
    FormsModule,
    TranslatePipe,
    LucidePackage,
    LucidePlus,
    LucideSearch,
    LucideArchive,
    LucideX,
    LucideSlidersHorizontal,
    LucideColumns3,
    LucideTriangleAlert,
  ],
  template: `
    <div class="erp-page fade-in">
      <div class="erp-header">
        <div>
          <h1>{{ 'CATALOG.PRODUCTS_TITLE' | translate }}</h1>
          <p class="cat-sub">
            <span class="tabular">{{ 'CATALOG.PRODUCTS_SUBTITLE_COUNT' | translate: { count: totalCount() } }}</span>
            <span class="cat-sep">·</span>
            <span>{{ (tenant.activeBranch() ? 'CATALOG.PRODUCTS_SUBTITLE_SCOPE' : 'CATALOG.PRODUCTS_SUBTITLE_NOSCOPE') | translate }}</span>
          </p>
        </div>
        <div class="erp-actions">
          @if (tenant.hasPermission('catalog.manage')) {
            <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" (click)="openCreate()" data-testid="btn-new-product">
              <svg lucidePlus [size]="16"></svg>
              {{ 'CATALOG.NEW_PRODUCT' | translate }}
            </button>
          }
        </div>
      </div>

      @if (errorMsg()) {
        <div class="mise-alert mise-alert-danger" role="alert">
          <div class="mise-alert-body">
            <svg lucideTriangleAlert [size]="16" style="flex-shrink:0;margin-top:1px"></svg>
            <span>{{ errorMsg() }}</span>
          </div>
          <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="reload(page())">
            {{ 'COMMON.RETRY' | translate }}
          </button>
        </div>
      }
      @if (toastMsg()) {
        <div class="mise-alert mise-alert-success" role="status" data-testid="catalog-toast">{{ toastMsg() }}</div>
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
          <div class="cat-toolbar-main">
            <div class="erp-search">
              <svg lucideSearch [size]="15"></svg>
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

            <button
              type="button"
              class="mise-btn mise-btn-secondary erp-btn-sm"
              [attr.aria-expanded]="filtersOpen()"
              data-testid="catalog-filters-toggle"
              (click)="filtersOpen.update(v => !v)"
            >
              <svg lucideSlidersHorizontal [size]="15"></svg>
              <span>{{ 'CATALOG.FILTERS' | translate }}</span>
              @if (activeFilterCount() > 0) {
                <span class="filter-count">{{ activeFilterCount() }}</span>
              }
            </button>

            <div class="col-menu-wrap desktop-only-inline">
              <button
                type="button"
                class="mise-btn mise-btn-secondary erp-btn-sm"
                [attr.aria-expanded]="columnsMenuOpen()"
                data-testid="catalog-columns-toggle"
                (click)="columnsMenuOpen.update(v => !v)"
              >
                <svg lucideColumns3 [size]="15"></svg>
                {{ 'CATALOG.COLUMNS' | translate }}
              </button>
              @if (columnsMenuOpen()) {
                <div class="col-popover" role="menu" data-testid="catalog-columns-menu">
                  <label class="col-opt"><input type="checkbox" [(ngModel)]="colPrefs.type" /> {{ 'CATALOG.COL_TYPE' | translate }}</label>
                  <label class="col-opt"><input type="checkbox" [(ngModel)]="colPrefs.category" /> {{ 'CATALOG.COL_CATEGORY' | translate }}</label>
                  <label class="col-opt"><input type="checkbox" [(ngModel)]="colPrefs.brand" /> {{ 'CATALOG.COL_BRAND' | translate }}</label>
                  <label class="col-opt"><input type="checkbox" [(ngModel)]="colPrefs.variants" /> {{ 'CATALOG.COL_VARIANTS' | translate }}</label>
                </div>
              }
            </div>
          </div>

          <!-- Quick filters on wide desktop, single collapsible panel on mobile/when toggled -->
          @if (filtersOpen()) {
            <div class="cat-filter-panel" data-testid="catalog-filter-panel">
              <select class="erp-select-sm" [(ngModel)]="filterType" (change)="reload(1)" data-testid="catalog-filter-type" [attr.aria-label]="'CATALOG.ALL_TYPES' | translate">
                <option value="">{{ 'CATALOG.ALL_TYPES' | translate }}</option>
                @for (t of productTypes; track t) {
                  <option [value]="t">{{ 'PTYPES.' + t | translate }}</option>
                }
              </select>

              <select class="erp-select-sm" [(ngModel)]="filterCategory" (change)="reload(1)" [attr.aria-label]="'CATALOG.ALL_CATEGORIES' | translate">
                <option value="">{{ 'CATALOG.ALL_CATEGORIES' | translate }}</option>
                @for (c of categories(); track c.id) {
                  <option [value]="c.id">{{ i18n.pick(c.name_i18n, c.code) }}</option>
                }
              </select>

              <select class="erp-select-sm" [(ngModel)]="filterBrand" (change)="reload(1)" [attr.aria-label]="'CATALOG.ALL_BRANDS' | translate">
                <option value="">{{ 'CATALOG.ALL_BRANDS' | translate }}</option>
                @for (b of brands(); track b.id) {
                  <option [value]="b.id">{{ b.name }}</option>
                }
              </select>

              <select class="erp-select-sm" [(ngModel)]="filterArchived" (change)="reload(1)" [attr.aria-label]="'COMMON.STATUS' | translate">
                <option value="false">{{ 'CATALOG.FILTER_ACTIVE' | translate }}</option>
                <option value="true">{{ 'CATALOG.FILTER_ARCHIVED' | translate }}</option>
                <option value="all">{{ 'CATALOG.FILTER_ALL' | translate }}</option>
              </select>

              @if (activeFilterCount() > 0) {
                <button type="button" class="mise-btn mise-btn-ghost erp-btn-sm" (click)="resetFilters()" data-testid="catalog-reset-filters">
                  {{ 'CATALOG.RESET_FILTERS' | translate }}
                </button>
              }
            </div>
          }
        </div>

        @if (loading()) {
          <div style="padding: 16px; display: flex; flex-direction: column; gap: 10px;">
            @for (i of [1,2,3,4,5,6]; track i) {
              <div class="erp-skeleton-row"></div>
            }
          </div>
        } @else if (products().length === 0) {
          <div class="erp-empty" data-testid="catalog-empty">
            <svg lucidePackage [size]="28"></svg>
            @if (hasSearchOrFilters()) {
              <h3>{{ 'CATALOG.EMPTY_SEARCH' | translate }}</h3>
              <p>{{ 'CATALOG.EMPTY_SEARCH_DESC' | translate }}</p>
              <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="resetFilters()">
                {{ 'CATALOG.RESET_FILTERS' | translate }}
              </button>
            } @else {
              <h3>{{ 'CATALOG.EMPTY_PRODUCTS' | translate }}</h3>
              <p>{{ 'CATALOG.EMPTY_PRODUCTS_DESC' | translate }}</p>
              @if (tenant.hasPermission('catalog.manage')) {
                <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" (click)="openCreate()">
                  <svg lucidePlus [size]="15"></svg>
                  {{ 'CATALOG.NEW_PRODUCT' | translate }}
                </button>
              }
            }
          </div>
        } @else {
          <!-- Desktop / Tablet Table -->
          <div class="desktop-only-table mise-table-wrap">
            <table class="erp-table" data-testid="products-table">
              <thead>
                <tr>
                  @if (tenant.hasPermission('catalog.manage')) {
                    <th style="width: 38px;">
                      <input type="checkbox" [checked]="allSelected()" (change)="toggleAll($event)" [attr.aria-label]="'CATALOG.BULK_SELECTED' | translate" />
                    </th>
                  }
                  <th class="sortable" (click)="toggleSort('name')">{{ 'CATALOG.COL_PRODUCT' | translate }}</th>
                  @if (showTypeColumn()) {
                    <th>{{ 'CATALOG.COL_TYPE' | translate }}</th>
                  }
                  @if (colPrefs.category) {
                    <th>{{ 'CATALOG.COL_CATEGORY' | translate }}</th>
                  }
                  @if (colPrefs.brand) {
                    <th>{{ 'CATALOG.COL_BRAND' | translate }}</th>
                  }
                  @if (canViewCost()) {
                    <th class="num">{{ 'CATALOG.COL_PURCHASE' | translate }}</th>
                  }
                  <th class="num sortable" (click)="toggleSort('retail_price')">{{ 'CATALOG.COL_RETAIL' | translate }}</th>
                  <th class="num sortable" (click)="toggleSort('stock_on_hand')">{{ 'CATALOG.COL_STOCK' | translate }}</th>
                  @if (colPrefs.variants) {
                    <th class="num">{{ 'CATALOG.COL_VARIANTS' | translate }}</th>
                  }
                </tr>
              </thead>
              <tbody>
                @for (p of products(); track p.id) {
                  <tr
                    class="clickable row-tall"
                    [class.row-active]="editingId() === p.id && drawerOpen()"
                    (click)="openDetail(p.id, $event)"
                    [attr.data-testid]="'prod-row-' + p.sku"
                  >
                    @if (tenant.hasPermission('catalog.manage')) {
                      <td (click)="$event.stopPropagation()">
                        <input type="checkbox" [checked]="isSelected(p.id)" (change)="toggleOne(p.id, $event)" [attr.aria-label]="p.name" />
                      </td>
                    }
                    <td>
                      <strong>{{ p.name }}</strong>
                      @if (p.is_archived) {
                        <span class="mise-badge mise-badge-neutral" style="margin-left:6px">{{ 'STATUS.archived' | translate }}</span>
                      }
                      <span class="sub mono">{{ p.sku }}{{ p.primary_barcode ? ' · ' + p.primary_barcode : '' }}</span>
                    </td>
                    @if (showTypeColumn()) {
                      <td><span class="mise-badge" [class]="typeBadge(p.product_type)">{{ 'PTYPES.' + p.product_type | translate }}</span></td>
                    }
                    @if (colPrefs.category) {
                      <td>{{ p.category_name_i18n ? i18n.pick(p.category_name_i18n, '') : '—' }}</td>
                    }
                    @if (colPrefs.brand) {
                      <td>{{ p.brand_name || '—' }}</td>
                    }
                    @if (canViewCost()) {
                      <td class="num text-muted">{{ money(p.purchase_price) }}</td>
                    }
                    <td class="num"><strong>{{ money(p.retail_price) }}</strong></td>
                    <td class="num" [class.text-warn]="isLowStock(p)">
                      @if (!p.track_inventory) {
                        <span class="text-muted">{{ 'CATALOG.STOCK_SERVICE_NA' | translate }}</span>
                      } @else if (p.stock_scope === 'branch_main' && p.stock_available !== null) {
                        <span>{{ qty(p.stock_available) }} {{ p.base_uom_symbol }}</span>
                        @if (p.stock_reserved && +p.stock_reserved > 0) {
                          <span class="sub">
                            {{ 'CATALOG.STOCK_RESERVED_HINT' | translate: { onHand: qty(p.stock_on_hand), reserved: qty(p.stock_reserved) } }}
                          </span>
                        }
                      } @else {
                        <span class="text-muted">—</span>
                      }
                    </td>
                    @if (colPrefs.variants) {
                      <td class="num text-muted">{{ p.variants_count }}</td>
                    }
                  </tr>
                }
              </tbody>
            </table>
          </div>

          <!-- Mobile Card List (no horizontal scrolling) -->
          <div class="mobile-card-list" data-testid="products-mobile-list">
            @for (p of products(); track p.id) {
              <div class="m-card clickable" (click)="openDetail(p.id, $event)" [attr.data-testid]="'prod-card-' + p.sku">
                <div class="m-card-top">
                  <div style="min-width:0">
                    <div class="m-card-title">{{ p.name }}</div>
                    <div class="m-card-sub mono">{{ p.sku }}</div>
                  </div>
                  <div class="m-card-price">{{ money(p.retail_price) }}</div>
                </div>
                <div class="m-card-meta">
                  <span>
                    @if (p.category_name_i18n) {
                      {{ i18n.pick(p.category_name_i18n, '') }}
                    }
                    @if (p.is_archived) {
                      <span class="mise-badge mise-badge-neutral">{{ 'STATUS.archived' | translate }}</span>
                    }
                  </span>
                  <span class="tabular" [class.text-warn]="isLowStock(p)">
                    @if (!p.track_inventory) {
                      {{ 'CATALOG.STOCK_SERVICE_NA' | translate }}
                    } @else if (p.stock_scope === 'branch_main' && p.stock_available !== null) {
                      <strong>{{ qty(p.stock_available) }}</strong> {{ p.base_uom_symbol }}
                    } @else {
                      —
                    }
                  </span>
                </div>
              </div>
            }
          </div>

          <div class="erp-pagination">
            <span class="tabular">{{ 'CATALOG.PRODUCTS_SUBTITLE_COUNT' | translate: { count: totalCount() } }}</span>
            <div class="erp-actions">
              <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" [disabled]="page() <= 1" (click)="reload(page() - 1)">
                {{ 'COMMON.PREV' | translate }}
              </button>
              <span class="tabular">{{ page() }} / {{ totalPages() }}</span>
              <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" [disabled]="page() >= totalPages()" (click)="reload(page() + 1)">
                {{ 'COMMON.NEXT' | translate }}
              </button>
            </div>
          </div>
        }
      </section>
    </div>

    @if (drawerOpen()) {
      <div class="erp-drawer-backdrop" (click)="requestCloseDrawer()">
        <div
          class="erp-drawer"
          role="dialog"
          aria-modal="true"
          [attr.aria-label]="(editingId() ? 'CATALOG.EDIT_PRODUCT' : 'CATALOG.NEW_PRODUCT') | translate"
          data-testid="product-drawer"
          (click)="$event.stopPropagation()"
        >
          <div class="erp-drawer-head">
            <h2>{{ (editingId() ? 'CATALOG.EDIT_PRODUCT' : 'CATALOG.NEW_PRODUCT') | translate }}</h2>
            <button
              type="button"
              class="mise-btn mise-btn-ghost erp-btn-sm"
              [attr.aria-label]="'COMMON.CLOSE' | translate"
              data-testid="product-drawer-close"
              (click)="requestCloseDrawer()"
            >
              <svg lucideX [size]="18"></svg>
            </button>
          </div>

          <div class="erp-drawer-body">
            @if (drawerError()) {
              <div class="mise-alert mise-alert-danger" role="alert">{{ drawerError() }}</div>
            }

            <div class="drawer-section">
              <h3>{{ 'CATALOG.SECTION_MAIN' | translate }}</h3>
              <div class="erp-form-grid">
                <div class="full">
                  <label class="mise-label" for="p-name">{{ 'CATALOG.FIELD_NAME' | translate }}</label>
                  <input
                    id="p-name"
                    class="mise-input"
                    [(ngModel)]="form.name"
                    (ngModelChange)="markDirty('name')"
                    [attr.aria-invalid]="fieldErrors()['name'] ? 'true' : null"
                    [attr.aria-describedby]="fieldErrors()['name'] ? 'p-name-err' : null"
                    data-testid="prod-form-name"
                  />
                  @if (fieldErrors()['name']) {
                    <span id="p-name-err" class="mise-field-error">{{ fieldErrors()['name'] }}</span>
                  }
                </div>
                <div>
                  <label class="mise-label" for="p-sku">{{ 'CATALOG.FIELD_SKU' | translate }}</label>
                  <input
                    id="p-sku"
                    class="mise-input mono"
                    [(ngModel)]="form.sku"
                    (ngModelChange)="markDirty('sku')"
                    [attr.aria-invalid]="fieldErrors()['sku'] ? 'true' : null"
                    [attr.aria-describedby]="fieldErrors()['sku'] ? 'p-sku-err' : null"
                    data-testid="prod-form-sku"
                  />
                  @if (fieldErrors()['sku']) {
                    <span id="p-sku-err" class="mise-field-error">{{ fieldErrors()['sku'] }}</span>
                  }
                </div>
                <div>
                  <label class="mise-label" for="p-type">{{ 'CATALOG.FIELD_TYPE' | translate }}</label>
                  <select id="p-type" class="mise-select" [(ngModel)]="form.product_type" (ngModelChange)="markDirty()">
                    @for (t of productTypes; track t) {
                      <option [value]="t">{{ 'PTYPES.' + t | translate }}</option>
                    }
                  </select>
                </div>
                <div>
                  <label class="mise-label" for="p-cat">{{ 'CATALOG.FIELD_CATEGORY' | translate }}</label>
                  <select id="p-cat" class="mise-select" [(ngModel)]="form.category" (ngModelChange)="markDirty()">
                    <option value="">—</option>
                    @for (c of categories(); track c.id) {
                      <option [value]="c.id">{{ i18n.pick(c.name_i18n, c.code) }}</option>
                    }
                  </select>
                </div>
                <div>
                  <label class="mise-label" for="p-brand">{{ 'CATALOG.FIELD_BRAND' | translate }}</label>
                  <select id="p-brand" class="mise-select" [(ngModel)]="form.brand" (ngModelChange)="markDirty()">
                    <option value="">—</option>
                    @for (b of brands(); track b.id) {
                      <option [value]="b.id">{{ b.name }}</option>
                    }
                  </select>
                </div>
                <div>
                  <label class="mise-label" for="p-uom">{{ 'CATALOG.FIELD_UOM' | translate }}</label>
                  <select id="p-uom" class="mise-select" [(ngModel)]="form.base_uom" (ngModelChange)="markDirty()">
                    @for (u of uoms(); track u.id) {
                      <option [value]="u.id">{{ i18n.pick(u.name_i18n, u.code) }} ({{ u.symbol }})</option>
                    }
                  </select>
                </div>
                @if (!editingId()) {
                  <div>
                    <label class="mise-label" for="p-bc">{{ 'CATALOG.FIELD_BARCODE' | translate }}</label>
                    <input id="p-bc" class="mise-input mono" [(ngModel)]="form.barcode" (ngModelChange)="markDirty()" />
                  </div>
                }
                <div class="full">
                  <label class="mise-label" for="p-desc">{{ 'CATALOG.FIELD_DESC' | translate }}</label>
                  <textarea id="p-desc" rows="2" class="mise-input" [(ngModel)]="form.description" (ngModelChange)="markDirty()"></textarea>
                </div>
              </div>
            </div>

            <div class="drawer-section">
              <h3>{{ 'CATALOG.SECTION_PRICES' | translate }}</h3>
              <div class="erp-form-grid">
                @if (canViewCost()) {
                  <div>
                    <label class="mise-label" for="p-buy">{{ 'CATALOG.FIELD_PURCHASE' | translate }} (AZN)</label>
                    <input id="p-buy" type="text" inputmode="decimal" class="mise-input tabular" [(ngModel)]="form.purchase_price" (ngModelChange)="markDirty('purchase_price')" />
                  </div>
                }
                <div>
                  <label class="mise-label" for="p-retail">{{ 'CATALOG.FIELD_RETAIL' | translate }} (AZN)</label>
                  <input
                    id="p-retail"
                    type="text"
                    inputmode="decimal"
                    class="mise-input tabular"
                    [(ngModel)]="form.retail_price"
                    (ngModelChange)="markDirty('retail_price')"
                    [attr.aria-invalid]="fieldErrors()['retail_price'] ? 'true' : null"
                    data-testid="prod-form-retail"
                  />
                  @if (fieldErrors()['retail_price']) {
                    <span class="mise-field-error">{{ fieldErrors()['retail_price'] }}</span>
                  }
                </div>
                <div>
                  <label class="mise-label" for="p-minp">{{ 'CATALOG.FIELD_MIN_PRICE' | translate }} (AZN)</label>
                  <input id="p-minp" type="text" inputmode="decimal" class="mise-input tabular" [(ngModel)]="form.min_price" (ngModelChange)="markDirty('min_price')" />
                </div>
                <div>
                  <label class="mise-label" for="p-mins">{{ 'CATALOG.FIELD_MIN_STOCK' | translate }}</label>
                  <input id="p-mins" type="text" inputmode="decimal" class="mise-input tabular" [(ngModel)]="form.min_stock_qty" (ngModelChange)="markDirty('min_stock_qty')" />
                </div>
              </div>

              @if (activeDetail(); as d) {
                @if (d.track_inventory && d.stock_scope === 'branch_main') {
                  <div class="stock-summary-strip">
                    <span>{{ 'SCOPE.STOCK_MAIN' | translate }}:</span>
                    <strong class="tabular">{{ 'PICKER.ON_HAND' | translate }}: {{ qty(d.stock_on_hand) }} {{ d.base_uom_symbol }}</strong>
                    <strong class="tabular">{{ 'PICKER.AVAILABLE' | translate }}: {{ qty(d.stock_available) }} {{ d.base_uom_symbol }}</strong>
                  </div>
                }
              }
            </div>

            @if (activeDetail(); as d) {
              <div class="drawer-section">
                <h3>{{ 'CATALOG.SECTION_VARIANTS' | translate }} ({{ d.variants.length }})</h3>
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
                      <span class="tabular">{{ money(v.effective_retail_price) }}</span>
                    </div>
                  }
                </div>
                @if (tenant.hasPermission('catalog.manage')) {
                  <div class="inline-add">
                    <input class="erp-input-sm" [placeholder]="'CATALOG.VARIANT_NAME_PLACEHOLDER' | translate" [(ngModel)]="newVarName" />
                    <input class="erp-input-sm mono" [placeholder]="'CATALOG.FIELD_SKU' | translate" [(ngModel)]="newVarSku" />
                    <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="addVariant(d.id)" [attr.aria-label]="'CATALOG.ADD_VARIANT' | translate">+</button>
                  </div>
                }

                <div class="erp-chip-row" style="margin-top:4px">
                  @for (bc of d.barcodes; track bc.id) {
                    <span class="mise-badge mise-badge-neutral mono">{{ bc.code }}</span>
                  }
                </div>
                @if (tenant.hasPermission('catalog.manage')) {
                  <div class="inline-add">
                    <input class="erp-input-sm mono" [placeholder]="'CATALOG.BARCODE_PLACEHOLDER' | translate" [(ngModel)]="newBarcode" />
                    <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="addBarcode(d.id)" [attr.aria-label]="'CATALOG.ADD_BARCODE' | translate">+</button>
                  </div>
                }
              </div>

              @if (d.attribute_values.length || attributes().length) {
                <div class="drawer-section">
                  <h3>{{ 'CATALOG.SECTION_ATTRS' | translate }}</h3>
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
            <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="requestCloseDrawer()">
              {{ 'COMMON.CLOSE' | translate }}
            </button>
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
    .cat-sub {
      display: flex;
      align-items: center;
      gap: 6px;
      flex-wrap: wrap;
    }

    .cat-toolbar-main {
      display: flex;
      align-items: center;
      gap: 8px;
      width: 100%;
      flex-wrap: wrap;
    }

    .cat-filter-panel {
      display: flex;
      align-items: center;
      gap: 8px;
      flex-wrap: wrap;
      width: 100%;
      padding-top: 8px;
      border-top: 1px solid var(--border-subtle);
    }

    .filter-count {
      display: inline-flex;
      align-items: center;
      justify-content: center;
      min-width: 18px;
      height: 18px;
      padding: 0 5px;
      border-radius: 999px;
      background: var(--accent-primary);
      color: #ffffff;
      font-size: 11px;
      font-weight: 600;
    }

    .col-menu-wrap {
      position: relative;
      margin-left: auto;
    }

    .col-popover {
      position: absolute;
      right: 0;
      top: calc(100% + 4px);
      min-width: 180px;
      background: var(--bg-surface);
      border: 1px solid var(--border-subtle);
      border-radius: var(--radius-sm);
      box-shadow: var(--shadow-overlay);
      padding: 8px;
      z-index: 30;
      display: flex;
      flex-direction: column;
      gap: 4px;
    }

    .col-opt {
      display: flex;
      align-items: center;
      gap: 8px;
      padding: 6px 8px;
      border-radius: 6px;
      font-size: 13px;
      cursor: pointer;
    }

    .col-opt:hover {
      background: var(--bg-surface-subtle);
    }

    .bulk-bar {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 12px;
      padding: 12px 16px;
      border-radius: var(--radius-sm);
      background: var(--accent-primary-soft);
      border: 1px solid #b7e2d7;
      font-size: 13px;
      flex-wrap: wrap;
    }

    .bulk-controls {
      display: flex;
      align-items: center;
      gap: 8px;
      flex-wrap: wrap;
    }

    .drawer-section {
      display: flex;
      flex-direction: column;
      gap: 12px;
      padding-bottom: 16px;
      border-bottom: 1px solid var(--border-subtle);
    }

    .drawer-section:last-child {
      border-bottom: none;
      padding-bottom: 0;
    }

    .drawer-section h3 {
      font-size: 14px;
      font-weight: 600;
      color: var(--text-primary);
    }

    .stock-summary-strip {
      display: flex;
      align-items: center;
      gap: 12px;
      flex-wrap: wrap;
      padding: 10px 12px;
      border-radius: var(--radius-sm);
      background: var(--bg-canvas);
      border: 1px solid var(--border-subtle);
      font-size: 13px;
      color: var(--text-secondary);
    }

    .mini-list {
      display: flex;
      flex-direction: column;
      gap: 6px;
    }

    .mini-row {
      display: flex;
      justify-content: space-between;
      align-items: center;
      gap: 8px;
      padding: 8px 12px;
      border-radius: var(--radius-sm);
      background: var(--bg-canvas);
      border: 1px solid var(--border-subtle);
      font-size: 13px;
    }

    .mini-row .sub {
      display: block;
      font-size: 12px;
      color: var(--text-secondary);
    }

    .inline-add {
      display: flex;
      gap: 8px;
      align-items: center;
      flex-wrap: wrap;
    }

    .inline-add input {
      flex: 1;
      min-width: 110px;
    }

    .desktop-only-inline {
      display: block;
    }

    @media (max-width: 767px) {
      .desktop-only-inline {
        display: none;
      }

      .cat-filter-panel {
        flex-direction: column;
        align-items: stretch;
      }

      .cat-sep {
        display: none;
      }

      .cat-toolbar-main .erp-search {
        flex: 1 1 100%;
      }
    }
  `,
})
export class CatalogProductsComponent implements OnDestroy {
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
  readonly drawerError = signal('');
  readonly fieldErrors = signal<Record<string, string>>({});
  readonly toastMsg = signal('');

  readonly categories = signal<CatalogCategory[]>([]);
  readonly brands = signal<Brand[]>([]);
  readonly uoms = signal<UnitOfMeasure[]>([]);
  readonly attributes = signal<AttributeDefinition[]>([]);

  readonly selectedIds = signal<string[]>([]);
  readonly drawerOpen = signal(false);
  readonly editingId = signal<string | null>(null);
  readonly activeDetail = signal<ProductDetail | null>(null);
  readonly dirty = signal(false);

  readonly filtersOpen = signal(typeof window !== 'undefined' ? window.innerWidth >= 1024 : true);
  readonly columnsMenuOpen = signal(false);

  colPrefs = { type: true, category: true, brand: true, variants: false };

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

  form = this.blankForm();

  private searchTimer: ReturnType<typeof setTimeout> | null = null;
  private lastOpener: HTMLElement | null = null;
  private readonly load$ = new Subject<{ companyId: string; branchId?: string; page: number }>();
  private readonly sub: Subscription;
  private readonly removeGuard: () => void;

  /** Automatically hides Type column when every visible row shares one product_type. */
  readonly showTypeColumn = computed(() => {
    if (!this.colPrefs.type) return false;
    const rows = this.products();
    if (rows.length === 0) return false;
    return new Set(rows.map((r) => r.product_type)).size > 1;
  });

  constructor() {
    this.removeGuard = this.tenant.registerSwitchGuard({
      allowSwitch: () => {
        if (!this.drawerOpen() || !this.dirty()) return true;
        const msg = this.discardConfirmText();
        return typeof window !== 'undefined' ? window.confirm(msg) : true;
      },
    });

    this.sub = this.load$
      .pipe(
        switchMap((req) =>
          this.erp
            .getProducts({
              company_id: req.companyId,
              branch_id: req.branchId,
              search: this.search,
              product_type: this.filterType,
              category_id: this.filterCategory,
              brand_id: this.filterBrand,
              is_archived: this.filterArchived,
              ordering: this.ordering,
              page: req.page,
            })
            .pipe(catchError((err) => of({ __err: err, companyId: req.companyId })))
        )
      )
      .subscribe((res) => {
        if ('__err' in res) {
          if (res.companyId !== this.tenant.activeCompany()?.id) return;
          const parsed = parseApiError(
            res.__err,
            'Не удалось загрузить каталог.',
            'Нет связи с сервером.'
          );
          this.errorMsg.set(parsed.message);
          this.loading.set(false);
          return;
        }
        this.products.set(res.results);
        this.totalCount.set(res.count);
        this.loading.set(false);
      });

    effect(() => {
      const company = this.tenant.activeCompany();
      const branch = this.tenant.activeBranch();
      const version = this.tenant.scopeVersion();
      void version;
      if (!company) return;
      // Clear stale rows/selections on company or branch switch.
      this.selectedIds.set([]);
      this.products.set([]);
      this.totalCount.set(0);
      this.drawerOpen.set(false);
      this.dirty.set(false);
      this.loadRefs(company.id);
      void branch?.id;
      this.reload(1);
    });
  }

  ngOnDestroy(): void {
    if (this.searchTimer) clearTimeout(this.searchTimer);
    this.sub.unsubscribe();
    this.removeGuard();
  }

  @HostListener('document:keydown.escape')
  onEscape(): void {
    if (this.columnsMenuOpen()) {
      this.columnsMenuOpen.set(false);
    } else if (this.drawerOpen()) {
      this.requestCloseDrawer();
    }
  }

  canViewCost(): boolean {
    return this.tenant.hasPermission('finance.view_cost');
  }

  totalPages(): number {
    return Math.max(1, Math.ceil(this.totalCount() / 20));
  }

  activeFilterCount(): number {
    let n = 0;
    if (this.filterType) n += 1;
    if (this.filterCategory) n += 1;
    if (this.filterBrand) n += 1;
    if (this.filterArchived !== 'false') n += 1;
    return n;
  }

  hasSearchOrFilters(): boolean {
    return Boolean(this.search.trim()) || this.activeFilterCount() > 0;
  }

  resetFilters(): void {
    this.search = '';
    this.filterType = '';
    this.filterCategory = '';
    this.filterBrand = '';
    this.filterArchived = 'false';
    this.reload(1);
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
    this.load$.next({
      companyId: company.id,
      branchId: this.tenant.activeBranch()?.id,
      page: targetPage,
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

  isLowStock(p: ProductListItem): boolean {
    return Boolean(
      p.track_inventory &&
        p.stock_scope === 'branch_main' &&
        p.stock_on_hand !== null &&
        Number(p.min_stock_qty) > 0 &&
        Number(p.stock_on_hand) < Number(p.min_stock_qty)
    );
  }

  money(v: string | null | undefined): string {
    return formatMoney(v, this.i18n.currentLang());
  }

  qty(v: string | null | undefined): string {
    return formatQty(v, this.i18n.currentLang());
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
          this.flash(`${r.updated_count}`);
          this.selectedIds.set([]);
          this.reload(this.page());
        },
        error: () => this.errorMsg.set(this.i18n.currentLang() === 'en' ? 'Bulk update failed.' : 'Ошибка массового обновления.'),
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
          this.flash(`${r.updated_count}`);
          this.selectedIds.set([]);
          this.bulkPricePct = null;
          this.reload(this.page());
        },
        error: () => this.errorMsg.set(this.i18n.currentLang() === 'en' ? 'Price update failed.' : 'Ошибка изменения цен.'),
      });
  }

  openCreate(): void {
    this.lastOpener = document.activeElement as HTMLElement | null;
    this.editingId.set(null);
    this.activeDetail.set(null);
    this.drawerError.set('');
    this.fieldErrors.set({});
    this.dirty.set(false);
    this.form = this.blankForm();
    this.form.base_uom = this.uoms()[0]?.id ?? '';
    this.drawerOpen.set(true);
  }

  openDetail(id: string, ev?: Event): void {
    this.lastOpener = (ev?.currentTarget as HTMLElement) ?? (document.activeElement as HTMLElement | null);
    this.editingId.set(id);
    this.drawerError.set('');
    this.fieldErrors.set({});
    this.dirty.set(false);
    this.drawerOpen.set(true);
    this.erp.getProduct(id, this.tenant.activeBranch()?.id).subscribe({
      next: (d) => {
        if (this.editingId() !== id) return;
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
      error: (err) => {
        this.drawerError.set(parseApiError(err, 'Не удалось загрузить товар.', 'Нет связи с сервером.').message);
      },
    });
  }

  markDirty(field?: string): void {
    this.dirty.set(true);
    if (field) {
      this.fieldErrors.update((fe) => {
        const copy = { ...fe };
        delete copy[field];
        return copy;
      });
    }
  }

  requestCloseDrawer(): void {
    if (this.dirty() && typeof window !== 'undefined' && !window.confirm(this.discardConfirmText())) {
      return;
    }
    this.drawerOpen.set(false);
    this.dirty.set(false);
    const opener = this.lastOpener;
    this.lastOpener = null;
    queueMicrotask(() => opener?.focus?.());
  }

  saveProduct(): void {
    const company = this.tenant.activeCompany();
    if (!company || this.saving()) return;
    const errs: Record<string, string> = {};
    if (!this.form.name.trim()) errs['name'] = this.requiredText();
    if (!this.form.sku.trim()) errs['sku'] = this.requiredText();
    if (Object.keys(errs).length > 0) {
      this.fieldErrors.set(errs);
      return;
    }

    this.saving.set(true);
    this.drawerError.set('');
    this.fieldErrors.set({});
    const payload: Record<string, unknown> = {
      company: company.id,
      name: this.form.name.trim(),
      sku: this.form.sku.trim(),
      product_type: this.form.product_type,
      category: this.form.category || null,
      brand: this.form.brand || null,
      base_uom: this.form.base_uom,
      retail_price: this.normalizeDecimalInput(this.form.retail_price),
      min_price: this.normalizeDecimalInput(this.form.min_price),
      min_stock_qty: this.normalizeDecimalInput(this.form.min_stock_qty),
      description: this.form.description,
    };
    if (this.canViewCost()) {
      payload['purchase_price'] = this.normalizeDecimalInput(this.form.purchase_price);
    }
    if (!this.editingId() && this.form.barcode.trim()) {
      payload['barcode'] = this.form.barcode.trim();
    }

    const req = this.editingId()
      ? this.erp.updateProduct(this.editingId()!, payload)
      : this.erp.createProduct(payload);

    req.subscribe({
      next: () => {
        this.saving.set(false);
        this.dirty.set(false);
        this.drawerOpen.set(false);
        this.flash(this.i18n.currentLang() === 'az' ? 'Dəyişikliklər yadda saxlandı.' : this.i18n.currentLang() === 'en' ? 'Changes saved.' : 'Изменения сохранены.');
        this.reload(this.page());
        queueMicrotask(() => this.lastOpener?.focus?.());
      },
      error: (err) => {
        this.saving.set(false);
        const parsed = parseApiError(err, 'Не удалось сохранить товар.', 'Нет связи с сервером.');
        this.fieldErrors.set(parsed.fieldErrors);
        this.drawerError.set(parsed.message);
      },
    });
  }

  addVariant(productId: string): void {
    if (!this.newVarName.trim() || !this.newVarSku.trim()) return;
    this.erp.addVariant(productId, { name: this.newVarName.trim(), sku: this.newVarSku.trim() }).subscribe({
      next: () => {
        this.newVarName = '';
        this.newVarSku = '';
        this.openDetail(productId);
        this.reload(this.page());
      },
      error: (err) => this.drawerError.set(parseApiError(err, 'Ошибка добавления варианта.', 'Нет связи с сервером.').message),
    });
  }

  addBarcode(productId: string): void {
    if (!this.newBarcode.trim()) return;
    this.erp.addBarcode(productId, { code: this.newBarcode.trim(), barcode_type: 'ean13' }).subscribe({
      next: () => {
        this.newBarcode = '';
        this.openDetail(productId);
      },
      error: (err) => this.drawerError.set(parseApiError(err, 'Ошибка добавления штрихкода.', 'Нет связи с сервером.').message),
    });
  }

  private normalizeDecimalInput(val: string | number | null | undefined): string {
    const s = String(val ?? '').trim().replace(',', '.');
    return s || '0';
  }

  private requiredText(): string {
    const l = this.i18n.currentLang();
    return l === 'az' ? 'Bu sahəni doldurun.' : l === 'en' ? 'This field is required.' : 'Заполните это поле.';
  }

  private discardConfirmText(): string {
    const l = this.i18n.currentLang();
    return l === 'az'
      ? 'Yadda saxlanmamış dəyişikliklər var. Forma yadda saxlanmadan bağlansın?'
      : l === 'en'
        ? 'You have unsaved changes. Close without saving?'
        : 'Есть несохранённые изменения. Закрыть форму без сохранения?';
  }

  private flash(msg: string): void {
    this.toastMsg.set(msg);
    setTimeout(() => this.toastMsg.set(''), 3000);
  }
}
