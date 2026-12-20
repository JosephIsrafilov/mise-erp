import { Component, HostListener, OnDestroy, effect, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { ActivatedRoute } from '@angular/router';
import { LucidePlus, LucideTriangleAlert, LucideX } from '@lucide/angular';
import { TranslatePipe } from '@ngx-translate/core';
import { Observable } from 'rxjs';

import { ErpApiService } from '../../core/erp-api.service';
import {
  AttributeDataType,
  AttributeDefinition,
  Brand,
  CatalogCategory,
  PriceList,
  PriceListItem,
  UnitConversion,
  UnitOfMeasure,
} from '../../core/erp.models';
import { formatMoney, formatQty, parseApiError } from '../../core/format';
import { I18nService } from '../../core/i18n.service';
import { TenantService } from '../../core/tenant.service';

type RefTab = 'categories' | 'attributes' | 'brands' | 'uoms' | 'price-lists';

@Component({
  selector: 'mise-catalog-refs',
  standalone: true,
  imports: [FormsModule, TranslatePipe, LucidePlus, LucideX, LucideTriangleAlert],
  template: `
    <div class="erp-page fade-in">
      <div class="erp-header">
        <div>
          @switch (tab()) {
            @case ('categories') { <h1>{{ 'CATALOG.CAT_TITLE' | translate }}</h1> }
            @case ('attributes') {
              <h1>{{ 'CATALOG.ATTR_TITLE' | translate }}</h1>
              <p>{{ 'CATALOG.ATTR_SUBTITLE' | translate }}</p>
            }
            @case ('brands') { <h1>{{ 'CATALOG.BRAND_TITLE' | translate }}</h1> }
            @case ('uoms') { <h1>{{ 'CATALOG.UOM_TITLE' | translate }}</h1> }
            @case ('price-lists') { <h1>{{ 'CATALOG.PL_TITLE' | translate }}</h1> }
          }
        </div>
        <div class="erp-actions">
          @if (tenant.hasPermission('catalog.manage')) {
            <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" (click)="openDrawer()" data-testid="btn-ref-new">
              <svg lucidePlus [size]="16"></svg>
              {{ 'COMMON.CREATE' | translate }}
            </button>
          }
        </div>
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
        @switch (tab()) {
          @case ('categories') {
            <div class="desktop-only-table mise-table-wrap">
              <table class="erp-table" data-testid="categories-table">
                <thead>
                  <tr>
                    <th>{{ 'COMMON.CODE' | translate }}</th>
                    <th>{{ 'CATALOG.FIELD_NAME' | translate }}</th>
                    <th>{{ 'CATALOG.CAT_PARENT' | translate }}</th>
                    <th>{{ 'SCOPE.PROFILE_MODE' | translate }}</th>
                    <th class="num">{{ 'DASHBOARD.KPI_PRODUCTS' | translate }}</th>
                  </tr>
                </thead>
                <tbody>
                  @for (c of categories(); track c.id) {
                    <tr>
                      <td class="mono">{{ c.code }}</td>
                      <td><strong>{{ i18n.pick(c.name_i18n, c.code) }}</strong></td>
                      <td class="mono text-muted">{{ c.parent_code || '—' }}</td>
                      <td><span class="mise-badge mise-badge-neutral">{{ 'MODES.' + c.applies_to_mode | translate }}</span></td>
                      <td class="num">{{ c.products_count }}</td>
                    </tr>
                  }
                </tbody>
              </table>
            </div>
            <div class="mobile-card-list">
              @for (c of categories(); track c.id) {
                <div class="m-card">
                  <div class="m-card-top">
                    <div>
                      <div class="m-card-title">{{ i18n.pick(c.name_i18n, c.code) }}</div>
                      <div class="m-card-sub mono">{{ c.code }}</div>
                    </div>
                    <span class="mise-badge mise-badge-neutral">{{ 'MODES.' + c.applies_to_mode | translate }}</span>
                  </div>
                </div>
              }
            </div>
          }

          @case ('attributes') {
            <div class="desktop-only-table mise-table-wrap">
              <table class="erp-table" data-testid="attributes-table">
                <thead>
                  <tr>
                    <th>{{ 'COMMON.CODE' | translate }}</th>
                    <th>{{ 'CATALOG.FIELD_NAME' | translate }}</th>
                    <th>{{ 'CATALOG.COL_TYPE' | translate }}</th>
                    <th>{{ 'CATALOG.ATTR_UNIT' | translate }}</th>
                    <th>{{ 'CATALOG.ATTR_VARIANT_AXIS' | translate }}</th>
                    <th>{{ 'CATALOG.ATTR_BATCH_LEVEL' | translate }}</th>
                  </tr>
                </thead>
                <tbody>
                  @for (a of attributes(); track a.id) {
                    <tr>
                      <td class="mono">{{ a.code }}</td>
                      <td><strong>{{ i18n.pick(a.name_i18n, a.code) }}</strong></td>
                      <td><span class="mise-badge mise-badge-info">{{ 'ATTR_TYPES.' + a.data_type | translate }}</span></td>
                      <td class="mono text-muted">{{ a.unit_label || '—' }}</td>
                      <td>{{ a.is_variant_axis ? ('COMMON.YES' | translate) : '—' }}</td>
                      <td>{{ a.is_batch_level ? ('COMMON.YES' | translate) : '—' }}</td>
                    </tr>
                  }
                </tbody>
              </table>
            </div>
            <div class="mobile-card-list">
              @for (a of attributes(); track a.id) {
                <div class="m-card">
                  <div class="m-card-top">
                    <div>
                      <div class="m-card-title">{{ i18n.pick(a.name_i18n, a.code) }}</div>
                      <div class="m-card-sub mono">{{ a.code }}</div>
                    </div>
                    <span class="mise-badge mise-badge-info">{{ 'ATTR_TYPES.' + a.data_type | translate }}</span>
                  </div>
                </div>
              }
            </div>
          }

          @case ('brands') {
            <div class="desktop-only-table mise-table-wrap">
              <table class="erp-table" data-testid="brands-table">
                <thead>
                  <tr>
                    <th>{{ 'COMMON.CODE' | translate }}</th>
                    <th>{{ 'CATALOG.FIELD_NAME' | translate }}</th>
                    <th>{{ 'CATALOG.FIELD_DESC' | translate }}</th>
                    <th class="num">{{ 'DASHBOARD.KPI_PRODUCTS' | translate }}</th>
                  </tr>
                </thead>
                <tbody>
                  @for (b of brands(); track b.id) {
                    <tr>
                      <td class="mono">{{ b.code }}</td>
                      <td><strong>{{ b.name }}</strong></td>
                      <td class="text-muted">{{ b.description || '—' }}</td>
                      <td class="num">{{ b.products_count }}</td>
                    </tr>
                  }
                </tbody>
              </table>
            </div>
            <div class="mobile-card-list">
              @for (b of brands(); track b.id) {
                <div class="m-card">
                  <div class="m-card-top">
                    <div>
                      <div class="m-card-title">{{ b.name }}</div>
                      <div class="m-card-sub mono">{{ b.code }}</div>
                    </div>
                    <span class="tabular text-muted">{{ b.products_count }}</span>
                  </div>
                </div>
              }
            </div>
          }

          @case ('uoms') {
            <div class="desktop-only-table mise-table-wrap">
              <table class="erp-table" data-testid="uoms-table">
                <thead>
                  <tr>
                    <th>{{ 'COMMON.CODE' | translate }}</th>
                    <th>{{ 'CATALOG.FIELD_NAME' | translate }}</th>
                    <th>{{ 'CATALOG.ATTR_UNIT' | translate }}</th>
                    <th class="num">{{ 'CATALOG.UOM_PRECISION' | translate }}</th>
                  </tr>
                </thead>
                <tbody>
                  @for (u of uoms(); track u.id) {
                    <tr>
                      <td class="mono">{{ u.code }}</td>
                      <td><strong>{{ i18n.pick(u.name_i18n, u.code) }}</strong></td>
                      <td class="mono">{{ u.symbol }}</td>
                      <td class="num">{{ u.precision }}</td>
                    </tr>
                  }
                </tbody>
              </table>
            </div>
            <div class="mobile-card-list">
              @for (u of uoms(); track u.id) {
                <div class="m-card">
                  <div class="m-card-top">
                    <div>
                      <div class="m-card-title">{{ i18n.pick(u.name_i18n, u.code) }}</div>
                      <div class="m-card-sub mono">{{ u.code }} · {{ u.symbol }}</div>
                    </div>
                    <span class="tabular text-muted">{{ u.precision }}</span>
                  </div>
                </div>
              }
            </div>
            @if (conversions().length) {
              <div style="border-top: 1px solid var(--border-subtle); padding: 12px 16px;">
                <h3 style="margin-bottom: 8px;">{{ 'CATALOG.UOM_CONV_NEW' | translate }}</h3>
                <div class="erp-chip-row">
                  @for (cv of conversions(); track cv.id) {
                    <span class="mise-badge mise-badge-neutral mono">1 {{ cv.from_uom_symbol }} = {{ cv.factor }} {{ cv.to_uom_symbol }}</span>
                  }
                </div>
              </div>
            }
          }

          @case ('price-lists') {
            <div class="desktop-only-table mise-table-wrap">
              <table class="erp-table" data-testid="pricelists-table">
                <thead>
                  <tr>
                    <th>{{ 'COMMON.CODE' | translate }}</th>
                    <th>{{ 'CATALOG.FIELD_NAME' | translate }}</th>
                    <th>{{ 'ORG.CURRENCY' | translate }}</th>
                    <th>{{ 'SCOPE.BRANCH' | translate }}</th>
                    <th class="num">{{ 'CATALOG.PL_ITEMS' | translate }}</th>
                  </tr>
                </thead>
                <tbody>
                  @for (pl of priceLists(); track pl.id) {
                    <tr class="clickable" (click)="openPriceListItems(pl)">
                      <td class="mono">{{ pl.code }}</td>
                      <td><strong>{{ pl.name }}</strong></td>
                      <td class="mono">{{ pl.currency }}</td>
                      <td>{{ pl.branch_name || ('ORG.ALL_BRANCHES' | translate) }}</td>
                      <td class="num">{{ pl.items_count }}</td>
                    </tr>
                  }
                </tbody>
              </table>
            </div>
            <div class="mobile-card-list">
              @for (pl of priceLists(); track pl.id) {
                <div class="m-card clickable" (click)="openPriceListItems(pl)">
                  <div class="m-card-top">
                    <div>
                      <div class="m-card-title">{{ pl.name }}</div>
                      <div class="m-card-sub mono">{{ pl.code }} · {{ pl.currency }}</div>
                    </div>
                    <span class="tabular text-muted">{{ pl.items_count }}</span>
                  </div>
                </div>
              }
            </div>
            @if (selectedPriceList(); as spl) {
              <div style="border-top: 1px solid var(--border-subtle); padding: 16px;">
                <h3 style="margin-bottom: 8px;">{{ spl.name }} — {{ 'CATALOG.PL_ITEMS' | translate }}</h3>
                <div class="mise-table-wrap">
                  <table class="erp-table">
                    <thead>
                      <tr>
                        <th>{{ 'CATALOG.COL_PRODUCT' | translate }}</th>
                        <th class="num">{{ 'CATALOG.PL_MIN_QTY' | translate }}</th>
                        <th class="num">{{ 'CATALOG.COL_RETAIL' | translate }}</th>
                      </tr>
                    </thead>
                    <tbody>
                      @for (it of priceListItems(); track it.id) {
                        <tr>
                          <td><strong>{{ it.product_name }}</strong><span class="sub mono">{{ it.variant_sku || it.product_sku }}</span></td>
                          <td class="num">{{ qty(it.min_qty) }}</td>
                          <td class="num"><strong>{{ money(it.price, spl.currency === 'AZN' ? '₼' : spl.currency) }}</strong></td>
                        </tr>
                      }
                    </tbody>
                  </table>
                </div>
              </div>
            }
          }
        }
      </section>
    </div>

    @if (drawerOpen()) {
      <div class="erp-drawer-backdrop" (click)="drawerOpen.set(false)">
        <div class="erp-drawer" role="dialog" aria-modal="true" (click)="$event.stopPropagation()">
          <div class="erp-drawer-head">
            <h2>{{ 'COMMON.CREATE' | translate }}</h2>
            <button type="button" class="mise-btn mise-btn-ghost erp-btn-sm" [attr.aria-label]="'COMMON.CLOSE' | translate" (click)="drawerOpen.set(false)"><svg lucideX [size]="18"></svg></button>
          </div>
          <div class="erp-drawer-body">
            @if (drawerError()) {
              <div class="mise-alert mise-alert-danger" role="alert">{{ drawerError() }}</div>
            }
            @switch (tab()) {
              @case ('categories') {
                <div class="erp-form-grid">
                  <div><label class="mise-label">{{ 'COMMON.CODE' | translate }}</label><input class="mise-input mono" [(ngModel)]="catForm.code" /></div>
                  <div>
                    <label class="mise-label">{{ 'CATALOG.CAT_PARENT' | translate }}</label>
                    <select class="mise-select" [(ngModel)]="catForm.parent">
                      <option value="">{{ 'CATALOG.CAT_ROOT' | translate }}</option>
                      @for (c of categories(); track c.id) {
                        <option [value]="c.id">{{ i18n.pick(c.name_i18n, c.code) }}</option>
                      }
                    </select>
                  </div>
                  <div class="full"><label class="mise-label">{{ 'CATALOG.NAME_RU' | translate }}</label><input class="mise-input" [(ngModel)]="catForm.ru" /></div>
                  <div><label class="mise-label">{{ 'CATALOG.NAME_AZ' | translate }}</label><input class="mise-input" [(ngModel)]="catForm.az" /></div>
                  <div><label class="mise-label">{{ 'CATALOG.NAME_EN' | translate }}</label><input class="mise-input" [(ngModel)]="catForm.en" /></div>
                </div>
              }
              @case ('attributes') {
                <div class="erp-form-grid">
                  <div><label class="mise-label">{{ 'COMMON.CODE' | translate }}</label><input class="mise-input mono" [(ngModel)]="attrForm.code" /></div>
                  <div>
                    <label class="mise-label">{{ 'CATALOG.COL_TYPE' | translate }}</label>
                    <select class="mise-select" [(ngModel)]="attrForm.data_type">
                      @for (dt of attrTypes; track dt) {
                        <option [value]="dt">{{ 'ATTR_TYPES.' + dt | translate }}</option>
                      }
                    </select>
                  </div>
                  <div class="full"><label class="mise-label">{{ 'CATALOG.NAME_RU' | translate }}</label><input class="mise-input" [(ngModel)]="attrForm.ru" /></div>
                  <div><label class="mise-label">{{ 'CATALOG.NAME_AZ' | translate }}</label><input class="mise-input" [(ngModel)]="attrForm.az" /></div>
                  <div><label class="mise-label">{{ 'CATALOG.NAME_EN' | translate }}</label><input class="mise-input" [(ngModel)]="attrForm.en" /></div>
                  <div><label class="mise-label">{{ 'CATALOG.ATTR_UNIT' | translate }}</label><input class="mise-input" [(ngModel)]="attrForm.unit_label" /></div>
                  <div class="full"><label class="mise-label">{{ 'CATALOG.ATTR_OPTIONS' | translate }}</label><input class="mise-input" [(ngModel)]="attrForm.optionsRaw" placeholder="S, M, L, XL" /></div>
                  <label style="display:flex;gap:8px;align-items:center;"><input type="checkbox" [(ngModel)]="attrForm.is_variant_axis" /> {{ 'CATALOG.ATTR_VARIANT_AXIS' | translate }}</label>
                  <label style="display:flex;gap:8px;align-items:center;"><input type="checkbox" [(ngModel)]="attrForm.is_batch_level" /> {{ 'CATALOG.ATTR_BATCH_LEVEL' | translate }}</label>
                </div>
              }
              @case ('brands') {
                <div class="erp-form-grid">
                  <div><label class="mise-label">{{ 'COMMON.CODE' | translate }}</label><input class="mise-input mono" [(ngModel)]="brandForm.code" /></div>
                  <div><label class="mise-label">{{ 'CATALOG.FIELD_NAME' | translate }}</label><input class="mise-input" [(ngModel)]="brandForm.name" /></div>
                  <div class="full"><label class="mise-label">{{ 'CATALOG.FIELD_DESC' | translate }}</label><input class="mise-input" [(ngModel)]="brandForm.description" /></div>
                </div>
              }
              @case ('uoms') {
                <div class="erp-form-grid">
                  <div><label class="mise-label">{{ 'COMMON.CODE' | translate }}</label><input class="mise-input mono" [(ngModel)]="uomForm.code" /></div>
                  <div><label class="mise-label">{{ 'CATALOG.ATTR_UNIT' | translate }}</label><input class="mise-input" [(ngModel)]="uomForm.symbol" /></div>
                  <div class="full"><label class="mise-label">{{ 'CATALOG.NAME_RU' | translate }}</label><input class="mise-input" [(ngModel)]="uomForm.ru" /></div>
                  <div><label class="mise-label">{{ 'CATALOG.UOM_PRECISION' | translate }}</label><input type="number" min="0" max="4" class="mise-input tabular" [(ngModel)]="uomForm.precision" /></div>
                </div>
              }
              @case ('price-lists') {
                <div class="erp-form-grid">
                  <div><label class="mise-label">{{ 'COMMON.CODE' | translate }}</label><input class="mise-input mono" [(ngModel)]="plForm.code" /></div>
                  <div><label class="mise-label">{{ 'CATALOG.FIELD_NAME' | translate }}</label><input class="mise-input" [(ngModel)]="plForm.name" /></div>
                  <div><label class="mise-label">{{ 'ORG.CURRENCY' | translate }}</label><input class="mise-input mono" [(ngModel)]="plForm.currency" /></div>
                </div>
              }
            }
          </div>
          <div class="erp-drawer-foot">
            <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="drawerOpen.set(false)">{{ 'COMMON.CANCEL' | translate }}</button>
            <button type="button" class="mise-btn mise-btn-primary erp-btn-sm" [disabled]="submitting()" (click)="save()">{{ 'COMMON.SAVE' | translate }}</button>
          </div>
        </div>
      </div>
    }
  `,
})
export class CatalogRefsComponent implements OnDestroy {
  private readonly route = inject(ActivatedRoute);
  private readonly erp = inject(ErpApiService);
  readonly tenant = inject(TenantService);
  readonly i18n = inject(I18nService);

  readonly attrTypes: AttributeDataType[] = ['text', 'number', 'decimal', 'select', 'boolean', 'date'];
  readonly tab = signal<RefTab>('categories');
  readonly drawerOpen = signal(false);
  readonly submitting = signal(false);
  readonly toastMsg = signal('');
  readonly errorMsg = signal('');
  readonly drawerError = signal('');

  readonly categories = signal<CatalogCategory[]>([]);
  readonly attributes = signal<AttributeDefinition[]>([]);
  readonly brands = signal<Brand[]>([]);
  readonly uoms = signal<UnitOfMeasure[]>([]);
  readonly conversions = signal<UnitConversion[]>([]);
  readonly priceLists = signal<PriceList[]>([]);
  readonly selectedPriceList = signal<PriceList | null>(null);
  readonly priceListItems = signal<PriceListItem[]>([]);

  catForm = { code: '', parent: '', ru: '', az: '', en: '' };
  attrForm = { code: '', data_type: 'text' as AttributeDataType, ru: '', az: '', en: '', unit_label: '', optionsRaw: '', is_variant_axis: false, is_batch_level: false };
  brandForm = { code: '', name: '', description: '' };
  uomForm = { code: '', symbol: '', ru: '', precision: 0 };
  plForm = { code: '', name: '', currency: 'AZN' };

  private readonly routeSub;

  constructor() {
    this.routeSub = this.route.data.subscribe((d) => {
      this.tab.set((d['tab'] as RefTab) || 'categories');
      this.selectedPriceList.set(null);
      this.drawerOpen.set(false);
      this.reload();
    });
    effect(() => {
      const company = this.tenant.activeCompany();
      const version = this.tenant.scopeVersion();
      void version;
      if (!company) return;
      this.categories.set([]);
      this.attributes.set([]);
      this.brands.set([]);
      this.uoms.set([]);
      this.conversions.set([]);
      this.priceLists.set([]);
      this.selectedPriceList.set(null);
      this.reload();
    });
  }

  ngOnDestroy(): void {
    this.routeSub.unsubscribe();
  }

  @HostListener('document:keydown.escape')
  onEsc(): void {
    if (this.drawerOpen()) this.drawerOpen.set(false);
  }

  money(v: string, sym = '₼'): string {
    return formatMoney(v, this.i18n.currentLang(), sym);
  }

  qty(v: string): string {
    return formatQty(v, this.i18n.currentLang());
  }

  openDrawer(): void {
    this.drawerError.set('');
    this.drawerOpen.set(true);
  }

  reload(): void {
    const company = this.tenant.activeCompany();
    if (!company) return;
    this.errorMsg.set('');
    this.erp.getCategories(company.id).subscribe({ next: (d) => this.categories.set(d) });
    this.erp.getAttributes(company.id).subscribe({ next: (d) => this.attributes.set(d) });
    this.erp.getBrands(company.id).subscribe({ next: (d) => this.brands.set(d) });
    this.erp.getUoms(company.id).subscribe({ next: (d) => this.uoms.set(d) });
    this.erp.getUomConversions(company.id).subscribe({ next: (d) => this.conversions.set(d) });
    this.erp.getPriceLists(company.id).subscribe({ next: (d) => this.priceLists.set(d) });
  }

  openPriceListItems(pl: PriceList): void {
    this.selectedPriceList.set(pl);
    this.erp.getPriceListItems(pl.id).subscribe({ next: (items) => this.priceListItems.set(items) });
  }

  save(): void {
    const company = this.tenant.activeCompany();
    if (!company || this.submitting()) return;
    let req: Observable<unknown>;
    if (this.tab() === 'categories') {
      req = this.erp.createCategory({
        company: company.id,
        code: this.catForm.code,
        parent: this.catForm.parent || null,
        name_i18n: { ru: this.catForm.ru, az: this.catForm.az || this.catForm.ru, en: this.catForm.en || this.catForm.ru },
      });
    } else if (this.tab() === 'attributes') {
      const opts = this.attrForm.optionsRaw
        .split(',')
        .map((s) => s.trim())
        .filter(Boolean)
        .map((v) => ({ value: v, label_i18n: { ru: v, az: v, en: v } }));
      req = this.erp.createAttribute({
        company: company.id,
        code: this.attrForm.code,
        data_type: this.attrForm.data_type,
        unit_label: this.attrForm.unit_label,
        name_i18n: { ru: this.attrForm.ru, az: this.attrForm.az || this.attrForm.ru, en: this.attrForm.en || this.attrForm.ru },
        options: opts,
        is_variant_axis: this.attrForm.is_variant_axis,
        is_batch_level: this.attrForm.is_batch_level,
      });
    } else if (this.tab() === 'brands') {
      req = this.erp.createBrand({ company: company.id, ...this.brandForm });
    } else if (this.tab() === 'uoms') {
      req = this.erp.createUom({
        company: company.id,
        code: this.uomForm.code,
        symbol: this.uomForm.symbol,
        precision: Number(this.uomForm.precision),
        name_i18n: { ru: this.uomForm.ru, az: this.uomForm.ru, en: this.uomForm.ru },
      });
    } else {
      req = this.erp.createPriceList({ company: company.id, ...this.plForm });
    }
    this.submitting.set(true);
    this.drawerError.set('');
    req.subscribe({
      next: () => {
        this.submitting.set(false);
        this.drawerOpen.set(false);
        this.toastMsg.set(this.i18n.currentLang() === 'en' ? 'Saved.' : 'Сохранено.');
        setTimeout(() => this.toastMsg.set(''), 2500);
        this.reload();
      },
      error: (err) => {
        this.submitting.set(false);
        this.drawerError.set(parseApiError(err, 'Ошибка сохранения.', 'Нет связи с сервером.').message);
      },
    });
  }
}
