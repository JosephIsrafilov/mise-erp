import {
  Component,
  ElementRef,
  EventEmitter,
  Input,
  OnChanges,
  OnDestroy,
  Output,
  SimpleChanges,
  ViewChild,
  inject,
  signal,
} from '@angular/core';
import { FormsModule } from '@angular/forms';
import { LucideChevronDown, LucideSearch, LucideX } from '@lucide/angular';
import { TranslatePipe } from '@ngx-translate/core';
import {
  Subject,
  Subscription,
  catchError,
  debounceTime,
  map,
  of,
  switchMap,
} from 'rxjs';

import { ErpApiService } from '../core/erp-api.service';
import { StockBalance, VariantSearchItem } from '../core/erp.models';
import { compareDecimal, formatQty } from '../core/format';
import { I18nService } from '../core/i18n.service';
import {
  VariantOption,
  moveHighlight,
  resolveEnterSelection,
} from '../core/variant-picker.logic';

interface SearchRequest {
  query: string;
  page: number;
  append: boolean;
}

@Component({
  selector: 'mise-variant-picker',
  standalone: true,
  imports: [FormsModule, TranslatePipe, LucideSearch, LucideX, LucideChevronDown],
  template: `
    <div class="vp-wrap" [class.vp-invalid]="invalid">
      @if (selected(); as sel) {
        <div class="vp-selected" data-testid="variant-picker-selected">
          <div class="vp-sel-main">
            <div class="vp-sel-title">
              <strong>{{ sel.productName }}</strong>
              @if (sel.variantName && sel.variantName !== sel.productName) {
                <span class="vp-var-tag">{{ sel.variantName }}</span>
              }
            </div>
            <div class="vp-sel-sub">
              <span class="mono">{{ sel.sku }}</span>
              <span>· {{ sel.uomSymbol }}</span>
              @if (showStock && sel.trackInventory) {
                @if (sel.stockStatus === 'error') {
                  <span class="vp-stock-pill err" data-testid="variant-picker-stock-error">
                    {{ 'PICKER.STOCK_ERROR' | translate }}
                    <button
                      type="button"
                      class="vp-inline-retry"
                      data-testid="variant-picker-stock-retry"
                      (click)="retrySelectedStock()"
                    >
                      {{ 'COMMON.RETRY' | translate }}
                    </button>
                  </span>
                } @else if (sel.stockStatus === 'zero') {
                  <span class="vp-stock-pill zero tabular" data-testid="variant-picker-stock-zero">
                    {{ 'PICKER.STOCK_ZERO' | translate }}
                  </span>
                } @else {
                  <span class="vp-stock-pill tabular">
                    {{ 'PICKER.ON_HAND' | translate }}: {{ qty(sel.onHandQty) }} ·
                    {{ 'PICKER.AVAILABLE' | translate }}: {{ qty(sel.availableQty) }}
                  </span>
                }
              }
            </div>
          </div>
          <button
            type="button"
            class="mise-btn mise-btn-ghost vp-clear-btn"
            [attr.aria-label]="'PICKER.CHANGE' | translate"
            data-testid="variant-picker-clear"
            (click)="clear()"
          >
            <svg lucideX [size]="15"></svg>
          </button>
        </div>
      } @else {
        <div class="vp-input-box">
          <svg lucideSearch [size]="15" class="vp-icon"></svg>
          <input
            #searchInput
            type="text"
            role="combobox"
            class="mise-input vp-input"
            [id]="inputId"
            [attr.aria-expanded]="open()"
            [attr.aria-controls]="inputId + '-listbox'"
            [attr.aria-activedescendant]="activeIndex() >= 0 ? inputId + '-opt-' + activeIndex() : null"
            [attr.aria-invalid]="invalid ? 'true' : null"
            [attr.aria-describedby]="describedBy || null"
            [placeholder]="'PICKER.PLACEHOLDER' | translate"
            autocomplete="off"
            data-testid="variant-picker-input"
            [(ngModel)]="query"
            (ngModelChange)="onQueryChange($event)"
            (focus)="onFocus()"
            (blur)="onBlur()"
            (keydown)="onKeyDown($event)"
          />
          <svg lucideChevronDown [size]="15" class="vp-chevron"></svg>
        </div>

        @if (open()) {
          <div
            class="vp-dropdown"
            role="listbox"
            [id]="inputId + '-listbox'"
            data-testid="variant-picker-dropdown"
            (mousedown)="$event.preventDefault()"
          >
            @if (stockError()) {
              <div class="vp-hint vp-hint-err" data-testid="variant-picker-stock-banner">
                <span>{{ 'PICKER.STOCK_ERROR' | translate }}</span>
                <button
                  type="button"
                  class="vp-inline-retry"
                  data-testid="variant-picker-stock-banner-retry"
                  (click)="triggerSearch(query, 1, false)"
                >
                  {{ 'COMMON.RETRY' | translate }}
                </button>
              </div>
            }

            @if (ambiguousCount() > 1) {
              <div class="vp-hint vp-hint-warn" data-testid="variant-picker-ambiguous">
                {{ 'PICKER.AMBIGUOUS' | translate: { count: ambiguousCount() } }}
              </div>
            }

            @if (loading()) {
              <div class="vp-state">{{ 'COMMON.LOADING' | translate }}</div>
            } @else if (loadError()) {
              <div class="vp-state vp-err">
                <span>{{ 'COMMON.NETWORK_ERROR' | translate }}</span>
                <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="triggerSearch(query, 1, false)">
                  {{ 'COMMON.RETRY' | translate }}
                </button>
              </div>
            } @else if (options().length === 0) {
              <div class="vp-state">{{ 'PICKER.EMPTY' | translate }}</div>
            } @else {
              @for (opt of options(); track opt.variantId; let idx = $index) {
                <button
                  type="button"
                  role="option"
                  class="vp-opt"
                  [id]="inputId + '-opt-' + idx"
                  [attr.aria-selected]="activeIndex() === idx"
                  [class.active]="activeIndex() === idx"
                  [attr.data-testid]="'variant-option-' + opt.sku"
                  (mouseenter)="activeIndex.set(idx)"
                  (click)="selectOption(opt)"
                >
                  <div class="vp-opt-top">
                    <span class="vp-opt-name">
                      <strong>{{ opt.productName }}</strong>
                      @if (opt.variantName && opt.variantName !== opt.productName) {
                        <span class="vp-var-tag">{{ opt.variantName }}</span>
                      }
                    </span>
                    <span class="vp-opt-uom">{{ opt.uomSymbol }}</span>
                  </div>
                  <div class="vp-opt-sub">
                    <span class="mono">{{ opt.sku }}</span>
                    @if (showStock && opt.trackInventory) {
                      @if (opt.stockStatus === 'error') {
                        <span class="text-danger">{{ 'PICKER.STOCK_ERROR' | translate }}</span>
                      } @else if (opt.stockStatus === 'zero') {
                        <span class="text-warn tabular">{{ 'PICKER.STOCK_ZERO' | translate }}</span>
                      } @else {
                        <span class="tabular" [class.text-warn]="opt.availableQty === '0'">
                          {{ 'PICKER.ON_HAND' | translate }}: {{ qty(opt.onHandQty) }} ·
                          {{ 'PICKER.AVAILABLE' | translate }}: {{ qty(opt.availableQty) }}
                        </span>
                      }
                    }
                  </div>
                </button>
              }

              @if (hasMore()) {
                <button
                  type="button"
                  class="vp-more"
                  [disabled]="loadingMore()"
                  data-testid="variant-picker-load-more"
                  (click)="loadMore()"
                >
                  {{ (loadingMore() ? 'COMMON.LOADING' : 'PICKER.LOAD_MORE') | translate }}
                </button>
              }
            }
          </div>
        }
      }
    </div>
  `,
  styles: `
    .vp-wrap {
      position: relative;
      width: 100%;
    }

    .vp-input-box {
      position: relative;
      display: flex;
      align-items: center;
    }

    .vp-icon {
      position: absolute;
      left: 12px;
      color: var(--text-secondary);
      pointer-events: none;
    }

    .vp-chevron {
      position: absolute;
      right: 12px;
      color: var(--text-secondary);
      pointer-events: none;
    }

    .vp-input {
      padding-left: 36px;
      padding-right: 34px;
    }

    .vp-selected {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 8px;
      padding: 8px 12px;
      border-radius: var(--radius-sm);
      border: 1px solid var(--accent-primary);
      background: var(--accent-primary-soft);
    }

    .vp-invalid .vp-selected {
      border-color: var(--accent-danger);
    }

    .vp-sel-main {
      min-width: 0;
      display: flex;
      flex-direction: column;
      gap: 2px;
    }

    .vp-sel-title,
    .vp-opt-name {
      display: flex;
      align-items: center;
      gap: 6px;
      flex-wrap: wrap;
      font-size: 14px;
      line-height: 20px;
      color: var(--text-primary);
    }

    .vp-var-tag {
      font-size: 12px;
      line-height: 16px;
      font-weight: 500;
      padding: 1px 6px;
      border-radius: 6px;
      background: var(--bg-surface);
      border: 1px solid var(--border-subtle);
      color: var(--text-secondary);
    }

    .vp-sel-sub,
    .vp-opt-sub {
      display: flex;
      align-items: center;
      gap: 8px;
      flex-wrap: wrap;
      font-size: 12px;
      line-height: 16px;
      color: var(--text-secondary);
    }

    .vp-stock-pill {
      font-weight: 600;
      color: #095848;
    }

    .vp-stock-pill.zero {
      color: var(--accent-warm);
    }

    .vp-stock-pill.err {
      color: var(--accent-danger);
      display: inline-flex;
      align-items: center;
      gap: 6px;
    }

    .vp-inline-retry {
      border: none;
      background: transparent;
      color: inherit;
      text-decoration: underline;
      font-weight: 600;
      font-size: 12px;
      padding: 0;
      cursor: pointer;
    }

    .vp-hint-err {
      background: #fef3f2;
      color: var(--accent-danger);
      font-weight: 600;
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 8px;
    }

    .vp-clear-btn {
      min-width: 36px;
      min-height: 36px;
      padding: 6px;
      flex-shrink: 0;
    }

    .vp-dropdown {
      position: absolute;
      top: calc(100% + 4px);
      left: 0;
      right: 0;
      z-index: 40;
      max-height: 320px;
      overflow-y: auto;
      background: var(--bg-surface);
      border: 1px solid var(--border-strong);
      border-radius: var(--radius-sm);
      box-shadow: var(--shadow-overlay);
      display: flex;
      flex-direction: column;
    }

    .vp-hint {
      padding: 8px 12px;
      font-size: 12px;
      line-height: 16px;
      border-bottom: 1px solid var(--border-subtle);
    }

    .vp-hint-warn {
      background: var(--accent-warm-soft);
      color: var(--accent-warm);
      font-weight: 600;
    }

    .vp-state {
      padding: 16px 12px;
      text-align: center;
      font-size: 13px;
      color: var(--text-secondary);
      display: flex;
      flex-direction: column;
      align-items: center;
      gap: 8px;
    }

    .vp-err {
      color: var(--accent-danger);
    }

    .vp-opt {
      width: 100%;
      border: none;
      border-bottom: 1px solid #efebe3;
      background: var(--bg-surface);
      padding: 10px 12px;
      text-align: left;
      cursor: pointer;
      display: flex;
      flex-direction: column;
      gap: 2px;
    }

    .vp-opt:last-of-type {
      border-bottom: none;
    }

    .vp-opt:hover,
    .vp-opt.active {
      background: var(--accent-primary-soft);
    }

    .vp-opt-top {
      display: flex;
      align-items: flex-start;
      justify-content: space-between;
      gap: 8px;
    }

    .vp-opt-uom {
      font-size: 12px;
      color: var(--text-secondary);
      white-space: nowrap;
    }

    .vp-more {
      width: 100%;
      border: none;
      border-top: 1px solid var(--border-subtle);
      background: var(--bg-surface-subtle);
      color: var(--accent-primary);
      font-weight: 600;
      font-size: 13px;
      padding: 10px 12px;
      min-height: 44px;
      cursor: pointer;
    }

    .vp-more:hover:not(:disabled) {
      background: var(--bg-surface-muted);
    }

    @media (max-width: 1023px) {
      .vp-clear-btn {
        min-width: 44px;
        min-height: 44px;
      }
      .vp-opt {
        min-height: 52px;
      }
    }
  `,
})
export class VariantPickerComponent implements OnChanges, OnDestroy {
  private readonly erp = inject(ErpApiService);
  private readonly i18n = inject(I18nService);

  @Input() companyId = '';
  @Input() branchId = '';
  @Input() warehouseId = '';
  @Input() showStock = true;
  @Input() inputId = 'variant-picker';
  @Input() invalid = false;
  @Input() describedBy = '';
  @Input() selectedOption: VariantOption | null = null;

  @Output() variantSelected = new EventEmitter<VariantOption | null>();

  @ViewChild('searchInput') private searchInput?: ElementRef<HTMLInputElement>;

  readonly options = signal<VariantOption[]>([]);
  readonly selected = signal<VariantOption | null>(null);
  readonly open = signal(false);
  readonly loading = signal(false);
  readonly loadingMore = signal(false);
  readonly loadError = signal(false);
  readonly stockError = signal(false);
  readonly hasMore = signal(false);
  readonly activeIndex = signal(-1);
  readonly ambiguousCount = signal(0);

  query = '';
  private currentPage = 1;
  private readonly search$ = new Subject<SearchRequest>();
  private readonly sub: Subscription;
  private stockRefreshSub?: Subscription;
  private blurTimer: ReturnType<typeof setTimeout> | null = null;
  private stockSeq = 0;

  constructor() {
    this.sub = this.search$
      .pipe(
        debounceTime(250),
        switchMap((req) => this.executeSearch(req))
      )
      .subscribe((res) => {
        if (!res) return;
        if (res.error) {
          this.loading.set(false);
          this.loadingMore.set(false);
          this.loadError.set(true);
          this.stockError.set(false);
          return;
        }
        this.loadError.set(false);
        this.stockError.set(res.stockError);
        this.loading.set(false);
        this.loadingMore.set(false);
        this.currentPage = res.page;
        this.hasMore.set(res.hasMore);
        if (res.append) {
          const seen = new Set(this.options().map((o) => o.variantId));
          const merged = [...this.options(), ...res.items.filter((x) => !seen.has(x.variantId))];
          this.options.set(merged);
        } else {
          this.options.set(res.items);
          this.activeIndex.set(res.items.length === 1 ? 0 : -1);
          this.ambiguousCount.set(0);
        }
      });
  }

  ngOnChanges(changes: SimpleChanges): void {
    if (changes['selectedOption']) {
      this.selected.set(this.selectedOption);
    }
    if (changes['warehouseId'] && !changes['warehouseId'].firstChange) {
      const sel = this.selected();
      if (sel && this.warehouseId && this.showStock) {
        this.refreshSelectedStock(sel);
      } else if (sel) {
        this.selected.set({ ...sel, onHandQty: null, availableQty: null });
      }
      if (this.open()) {
        this.triggerSearch(this.query, 1, false);
      }
    }
    if (changes['companyId'] && !changes['companyId'].firstChange) {
      this.clear(false);
      this.options.set([]);
    }
  }

  ngOnDestroy(): void {
    this.sub.unsubscribe();
    this.stockRefreshSub?.unsubscribe();
    if (this.blurTimer) {
      clearTimeout(this.blurTimer);
      this.blurTimer = null;
    }
  }

  qty(v: string | null): string {
    if (v === null || v === undefined) return '0';
    return formatQty(v, this.i18n.currentLang());
  }

  onFocus(): void {
    if (this.blurTimer) {
      clearTimeout(this.blurTimer);
      this.blurTimer = null;
    }
    this.open.set(true);
    if (this.options().length === 0 && !this.loading()) {
      this.triggerSearch(this.query, 1, false);
    }
  }

  onBlur(): void {
    if (this.blurTimer) clearTimeout(this.blurTimer);
    this.blurTimer = setTimeout(() => {
      this.open.set(false);
      this.blurTimer = null;
    }, 120);
  }

  onQueryChange(val: string): void {
    if (this.blurTimer) {
      clearTimeout(this.blurTimer);
      this.blurTimer = null;
    }
    this.ambiguousCount.set(0);
    this.activeIndex.set(-1);
    this.open.set(true);
    this.triggerSearch(val, 1, false);
  }

  triggerSearch(query: string, page: number, append: boolean): void {
    if (!this.companyId) return;
    if (append) {
      this.loadingMore.set(true);
    } else {
      this.loading.set(true);
      this.loadError.set(false);
    }
    this.search$.next({ query, page, append });
  }

  loadMore(): void {
    if (!this.hasMore() || this.loadingMore()) return;
    this.triggerSearch(this.query, this.currentPage + 1, true);
  }

  onKeyDown(ev: KeyboardEvent): void {
    if (ev.key === 'ArrowDown') {
      ev.preventDefault();
      if (!this.open()) this.onFocus();
      this.activeIndex.set(moveHighlight(this.activeIndex(), 1, this.options().length));
    } else if (ev.key === 'ArrowUp') {
      ev.preventDefault();
      this.activeIndex.set(moveHighlight(this.activeIndex(), -1, this.options().length));
    } else if (ev.key === 'Escape') {
      ev.preventDefault();
      ev.stopPropagation();
      this.open.set(false);
    } else if (ev.key === 'Enter') {
      ev.preventDefault();
      const res = resolveEnterSelection(this.query, this.options(), this.activeIndex());
      if (res.kind === 'select') {
        this.selectOption(res.option);
      } else if (res.kind === 'ambiguous') {
        this.open.set(true);
        this.ambiguousCount.set(res.count);
      }
    }
  }

  selectOption(opt: VariantOption): void {
    this.selected.set(opt);
    this.query = '';
    this.open.set(false);
    this.ambiguousCount.set(0);
    this.variantSelected.emit(opt);
    if (this.warehouseId && this.showStock && opt.trackInventory) {
      this.refreshSelectedStock(opt);
    }
  }

  clear(focus = true): void {
    this.selected.set(null);
    this.query = '';
    this.ambiguousCount.set(0);
    this.activeIndex.set(-1);
    this.variantSelected.emit(null);
    if (focus) {
      queueMicrotask(() => this.searchInput?.nativeElement.focus());
    }
  }

  retrySelectedStock(): void {
    const sel = this.selected();
    if (sel) this.refreshSelectedStock(sel);
  }

  private refreshSelectedStock(opt: VariantOption): void {
    this.stockRefreshSub?.unsubscribe();
    if (!this.warehouseId) return;
    const seq = ++this.stockSeq;
    const expectedWh = this.warehouseId;
    this.stockRefreshSub = this.erp
      .getBalances({
        warehouse_id: expectedWh,
        location_type: 'main',
        variant_ids: opt.variantId,
        page_size: 20,
      })
      .pipe(catchError(() => of(null)))
      .subscribe((res) => {
        if (seq !== this.stockSeq || this.warehouseId !== expectedWh || this.selected()?.variantId !== opt.variantId) {
          return;
        }
        if (!res) {
          const errored: VariantOption = {
            ...opt,
            onHandQty: null,
            availableQty: null,
            stockStatus: 'error',
          };
          this.selected.set(errored);
          this.variantSelected.emit(errored);
          return;
        }
        const match = res.results.find((b) => b.variant === opt.variantId);
        const onHand = match ? match.on_hand_qty : '0';
        const avail = match ? match.available_qty : '0';
        const updated: VariantOption = {
          ...opt,
          onHandQty: onHand,
          availableQty: avail,
          stockStatus: compareDecimal(onHand, '0') === 0 ? 'zero' : 'ok',
        };
        this.selected.set(updated);
        this.variantSelected.emit(updated);
      });
  }

  private executeSearch(req: SearchRequest) {
    if (!this.companyId) {
      return of({ items: [] as VariantOption[], page: 1, hasMore: false, append: false, error: false, stockError: false });
    }
    const expectedWh = this.warehouseId;
    return this.erp
      .searchVariants({
        company_id: this.companyId,
        search: req.query.trim(),
        page: req.page,
        page_size: 20,
      })
      .pipe(
        switchMap((res) => {
          const variants = res.results;
          const hasMore = Boolean(res.next);
          if (variants.length === 0) {
            return of({ items: [] as VariantOption[], page: req.page, hasMore: false, append: req.append, error: false, stockError: false });
          }
          const trackedIds = variants.filter((v) => v.track_inventory).map((v) => v.id);
          if (!this.showStock || !expectedWh || trackedIds.length === 0) {
            const items = variants.map((v: VariantSearchItem): VariantOption => ({
              variantId: v.id,
              productId: v.product,
              productName: v.product_name,
              variantName: v.variant_name,
              sku: v.sku,
              barcodes: v.barcodes,
              uomSymbol: v.uom_symbol,
              trackInventory: v.track_inventory,
              onHandQty: null,
              availableQty: null,
              stockStatus: v.track_inventory ? 'no_warehouse' : 'not_tracked',
            }));
            return of({ items, page: req.page, hasMore, append: req.append, error: false, stockError: false });
          }
          // Exactly ONE batched balance request per page using explicit variant_ids.
          return this.erp
            .getBalances({
              warehouse_id: expectedWh,
              location_type: 'main',
              variant_ids: trackedIds.join(','),
              page_size: 100,
            })
            .pipe(
              map((bRes) => {
                const balByVariant = new Map<string, StockBalance>();
                for (const b of bRes.results) {
                  balByVariant.set(b.variant, b);
                }
                const items = variants.map((v: VariantSearchItem): VariantOption => {
                  if (!v.track_inventory) {
                    return {
                      variantId: v.id,
                      productId: v.product,
                      productName: v.product_name,
                      variantName: v.variant_name,
                      sku: v.sku,
                      barcodes: v.barcodes,
                      uomSymbol: v.uom_symbol,
                      trackInventory: false,
                      onHandQty: null,
                      availableQty: null,
                      stockStatus: 'not_tracked',
                    };
                  }
                  const bal = balByVariant.get(v.id);
                  const onHand = bal ? bal.on_hand_qty : '0';
                  const avail = bal ? bal.available_qty : '0';
                  return {
                    variantId: v.id,
                    productId: v.product,
                    productName: v.product_name,
                    variantName: v.variant_name,
                    sku: v.sku,
                    barcodes: v.barcodes,
                    uomSymbol: v.uom_symbol,
                    trackInventory: true,
                    onHandQty: onHand,
                    availableQty: avail,
                    stockStatus: compareDecimal(onHand, '0') === 0 ? 'zero' : 'ok',
                  };
                });
                return { items, page: req.page, hasMore, append: req.append, error: false, stockError: false };
              }),
              catchError(() => {
                const items = variants.map((v: VariantSearchItem): VariantOption => ({
                  variantId: v.id,
                  productId: v.product,
                  productName: v.product_name,
                  variantName: v.variant_name,
                  sku: v.sku,
                  barcodes: v.barcodes,
                  uomSymbol: v.uom_symbol,
                  trackInventory: v.track_inventory,
                  onHandQty: null,
                  availableQty: null,
                  stockStatus: v.track_inventory ? 'error' : 'not_tracked',
                }));
                return of({ items, page: req.page, hasMore, append: req.append, error: false, stockError: true });
              })
            );
        }),
        catchError(() =>
          of({ items: [] as VariantOption[], page: req.page, hasMore: false, append: req.append, error: true, stockError: false })
        )
      );
  }
}
