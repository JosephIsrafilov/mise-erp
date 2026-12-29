import { Component, effect, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { TranslatePipe } from '@ngx-translate/core';

import { RestaurantApiService } from '../../core/restaurant-api.service';
import { RecipeItem, SkewerBatch, SkewerCandidate, TerminalMenuItem } from '../../core/restaurant.models';
import { TenantService } from '../../core/tenant.service';
import { computeSkewerPreview } from '../../core/terminal.logic';

interface RecipeDraftRow {
  ingredient_variant_id: string;
  qty: string;
  applies_on_order_type: string;
}

@Component({
  selector: 'mise-skewer-recipes',
  standalone: true,
  imports: [FormsModule, TranslatePipe],
  template: `
    <div class="erp-page fade-in" data-testid="skewer-recipes-page">
      <div class="erp-header">
        <div>
          <h1>{{ 'REST.TITLE' | translate }}</h1>
          <p class="text-muted">{{ tenant.activeBranch()?.name }}</p>
        </div>
        <div class="head-btns">
          <button type="button" class="mise-btn mise-btn-secondary" [class.active-tab]="tab() === 'skewers'" (click)="tab.set('skewers')">
            🥩 {{ 'REST.TAB_SKEWERS' | translate }}
          </button>
          <button type="button" class="mise-btn mise-btn-secondary" [class.active-tab]="tab() === 'recipes'" (click)="tab.set('recipes')" data-testid="tab-recipes-btn">
            📋 {{ 'REST.TAB_RECIPES' | translate }}
          </button>
          @if (tab() === 'skewers') {
            <button type="button" class="mise-btn mise-btn-primary" (click)="mountOpen.set(true)" data-testid="open-mount-skewer-btn">
              + {{ 'REST.MOUNT_SKEWER' | translate }}
            </button>
          } @else {
            <button type="button" class="mise-btn mise-btn-primary" (click)="openRecipeModal()" data-testid="open-new-recipe-btn">
              + {{ 'REST.NEW_RECIPE' | translate }}
            </button>
          }
        </div>
      </div>

      @if (msg()) {
        <div class="mise-alert mise-alert-success">{{ msg() }}</div>
      }
      @if (err()) {
        <div class="mise-alert mise-alert-danger">{{ err() }}</div>
      }

      @if (tab() === 'skewers') {
        <div class="skewer-grid">
          @for (s of skewers(); track s.id) {
            <section class="erp-panel skw-card" [class.closed]="s.status === 'closed'" [attr.data-testid]="'skewer-card-' + s.number">
              <div class="skw-head">
                <div>
                  <span class="mono skw-num">{{ s.number }}</span>
                  <span class="mise-badge" [class.mise-badge-teal]="s.status === 'active'" [class.mise-badge-neutral]="s.status === 'closed'">
                    {{ s.status === 'active' ? ('REST.STATUS_ACTIVE' | translate) : ('REST.STATUS_CLOSED' | translate) }}
                  </span>
                </div>
                @if (s.status === 'active') {
                  <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="openCloseModal(s)" [attr.data-testid]="'close-skewer-' + s.number">
                    {{ 'REST.CLOSE_WEIGH' | translate }}
                  </button>
                }
              </div>

              <div class="skw-title">{{ s.raw_name }} → {{ s.cooked_name }}</div>

              <div class="skw-bar-wrap">
                <div class="skw-bar">
                  <div class="skw-fill" [style.width.%]="progressPct(s)"></div>
                </div>
                <div class="skw-bar-meta tabular">
                  <span>{{ 'REST.REMAINING' | translate }}: <strong>{{ s.remaining_kg }} kg</strong> (~{{ s.estimated_portions_100g }} {{ 'REST.PORTIONS_SHORT' | translate }})</span>
                  <span>{{ s.expected_cooked_kg }} kg ({{ s.expected_yield_pct }}%)</span>
                </div>
              </div>

              <div class="skw-metrics tabular">
                <div><small>{{ 'REST.RAW_WEIGHT' | translate }}</small><strong>{{ s.raw_weight_kg }} kg</strong></div>
                @if (s.effective_unit_cost) {
                  <div><small>{{ 'REST.COOKED_COST' | translate }}</small><strong>{{ s.effective_unit_cost }} ₼/kg</strong></div>
                }
                @if (s.variance_kg !== null) {
                  <div [class.neg]="Number(s.variance_kg) < 0">
                    <small>{{ 'REST.VARIANCE' | translate }}</small>
                    <strong>{{ s.variance_kg }} kg @if (s.variance_value) { ({{ s.variance_value }} ₼) }</strong>
                  </div>
                }
              </div>
            </section>
          }
        </div>
      } @else {
        <div class="recipe-grid">
          @for (r of recipes(); track r.id) {
            <section class="erp-panel rec-card" [attr.data-testid]="'recipe-card-' + r.id">
              <div class="skw-head">
                <strong>{{ r.product_name }} <span class="text-muted">v{{ r.version }}</span></strong>
                <span class="mise-badge mise-badge-info">{{ r.prep_station }}</span>
              </div>
              <div class="rec-prices tabular">
                <span>{{ 'REST.RETAIL' | translate }}: <strong>{{ r.retail_price }} ₼</strong></span>
                @if (r.estimated_food_cost) {
                  <span>{{ 'REST.FOOD_COST' | translate }}: <strong>{{ r.estimated_food_cost }} ₼</strong></span>
                  <span>{{ 'REST.MARGIN' | translate }}: <strong>{{ r.estimated_margin_percent ?? '—' }}%</strong></span>
                }
              </div>
              <table class="erp-table">
                <tbody>
                  @for (l of r.lines; track l.id) {
                    <tr>
                      <td>
                        {{ l.ingredient_name }}
                        @if (l.applies_on_order_type) {
                          <span class="mise-badge mise-badge-warm">{{ l.applies_on_order_type }}</span>
                        }
                      </td>
                      <td class="num">{{ l.qty }} {{ l.uom_symbol }}</td>
                      @if (l.est_line_cost) {
                        <td class="num">{{ l.est_line_cost }} ₼</td>
                      }
                    </tr>
                  }
                </tbody>
              </table>
            </section>
          }
        </div>
      }

      <!-- Mount Skewer Modal -->
      @if (mountOpen()) {
        <div class="modal-bg" (click)="mountOpen.set(false)"></div>
        <div class="modal-box" role="dialog" data-testid="mount-skewer-modal">
          <h2>{{ 'REST.MOUNT_SKEWER' | translate }}</h2>
          <label class="mise-label">{{ 'REST.RAW_MEAT' | translate }}</label>
          <select class="mise-select" [(ngModel)]="rawVariantId">
            @for (c of rawCandidates(); track c.variant_id) {
              <option [value]="c.variant_id">{{ c.product_name }} ({{ c.on_hand_qty }} {{ c.uom_symbol }})</option>
            }
          </select>
          <label class="mise-label">{{ 'REST.COOKED_MEAT' | translate }}</label>
          <select class="mise-select" [(ngModel)]="cookedVariantId">
            @for (c of cookedCandidates(); track c.variant_id) {
              <option [value]="c.variant_id">{{ c.product_name }}</option>
            }
          </select>
          <div class="two-inp">
            <div>
              <label class="mise-label">{{ 'REST.RAW_WEIGHT' | translate }} (kg)</label>
              <input class="mise-input tabular" type="text" [(ngModel)]="rawWeightKg" data-testid="mount-raw-kg" />
            </div>
            <div>
              <label class="mise-label">{{ 'REST.YIELD_PCT' | translate }} (%)</label>
              <input class="mise-input tabular" type="text" [(ngModel)]="yieldPct" data-testid="mount-yield-pct" />
            </div>
          </div>
          <div class="preview-box">{{ 'REST.EXPECTED_COOKED' | translate }}: <strong>{{ previewCooked() }} kg</strong></div>
          <div class="modal-actions">
            <button type="button" class="mise-btn mise-btn-secondary" (click)="mountOpen.set(false)">{{ 'COMMON.CANCEL' | translate }}</button>
            <button type="button" class="mise-btn mise-btn-primary" [disabled]="busy()" (click)="submitMount()" data-testid="submit-mount-skewer">
              {{ 'REST.MOUNT_SKEWER' | translate }}
            </button>
          </div>
        </div>
      }

      <!-- Close / Weigh Skewer Modal -->
      @if (closeTarget(); as ct) {
        <div class="modal-bg" (click)="closeTarget.set(null)"></div>
        <div class="modal-box" role="dialog" data-testid="close-skewer-modal">
          <h2>{{ 'REST.CLOSE_WEIGH' | translate }} · {{ ct.number }}</h2>
          <p class="text-muted">{{ 'REST.THEORETICAL_LEFT' | translate }}: <strong>{{ ct.remaining_kg }} kg</strong></p>
          <div class="two-inp">
            <div>
              <label class="mise-label">{{ 'REST.ACTUAL_LEFTOVER' | translate }} (kg)</label>
              <input class="mise-input tabular" type="text" [(ngModel)]="actualLeftover" data-testid="close-leftover-kg" />
            </div>
            <div>
              <label class="mise-label">{{ 'REST.SCRAP_KG' | translate }} (kg)</label>
              <input class="mise-input tabular" type="text" [(ngModel)]="scrapKg" data-testid="close-scrap-kg" />
            </div>
          </div>
          <div class="modal-actions">
            <button type="button" class="mise-btn mise-btn-secondary" (click)="closeTarget.set(null)">{{ 'COMMON.CANCEL' | translate }}</button>
            <button type="button" class="mise-btn mise-btn-primary" [disabled]="busy()" (click)="submitClose()" data-testid="submit-close-skewer">
              {{ 'COMMON.SAVE' | translate }}
            </button>
          </div>
        </div>
      }

      <!-- Create Recipe Modal -->
      @if (recipeOpen()) {
        <div class="modal-bg" (click)="recipeOpen.set(false)"></div>
        <div class="modal-box modal-wide" role="dialog" data-testid="new-recipe-modal">
          <h2>{{ 'REST.NEW_RECIPE' | translate }}</h2>
          <div class="two-inp">
            <div>
              <label class="mise-label">{{ 'REST.RECIPE_PRODUCT' | translate }}</label>
              <select class="mise-select" [(ngModel)]="recipeProductId">
                @for (d of menuProducts(); track d.product_id) {
                  <option [value]="d.product_id">{{ d.product_name }} ({{ d.sku }})</option>
                }
              </select>
            </div>
            <div>
              <label class="mise-label">{{ 'REST.RECIPE_STATION' | translate }}</label>
              <select class="mise-select" [(ngModel)]="recipeStation">
                <option value="doner">{{ 'KDS.STATION_DONER' | translate }}</option>
                <option value="hot">{{ 'KDS.STATION_HOT' | translate }}</option>
                <option value="bar">{{ 'KDS.STATION_BAR' | translate }}</option>
              </select>
            </div>
          </div>

          <div class="ing-list">
            @for (row of recipeDraft(); track $index) {
              <div class="ing-row">
                <select class="mise-select" [(ngModel)]="row.ingredient_variant_id">
                  @for (c of candidates(); track c.variant_id) {
                    <option [value]="c.variant_id">{{ c.product_name }} ({{ c.uom_symbol }})</option>
                  }
                </select>
                <input class="mise-input tabular" type="text" [(ngModel)]="row.qty" placeholder="0.1000" />
                <select class="mise-select" [(ngModel)]="row.applies_on_order_type">
                  <option value="">{{ 'REST.RECIPE_ALL_TYPES' | translate }}</option>
                  <option value="takeaway">{{ 'TERM.TAKEAWAY' | translate }}</option>
                  <option value="dine_in">{{ 'TERM.DINE_IN' | translate }}</option>
                </select>
                <button type="button" class="mise-btn mise-btn-ghost erp-btn-sm" (click)="removeRecipeRow($index)">✕</button>
              </div>
            }
          </div>

          <button type="button" class="mise-btn mise-btn-secondary erp-btn-sm" style="align-self:flex-start" (click)="addRecipeRow()">
            {{ 'REST.RECIPE_ADD_ING' | translate }}
          </button>

          <div class="modal-actions">
            <button type="button" class="mise-btn mise-btn-secondary" (click)="recipeOpen.set(false)">{{ 'COMMON.CANCEL' | translate }}</button>
            <button type="button" class="mise-btn mise-btn-primary" [disabled]="busy() || !recipeProductId || recipeDraft().length === 0" (click)="submitRecipe()" data-testid="submit-new-recipe">
              {{ 'COMMON.SAVE' | translate }}
            </button>
          </div>
        </div>
      }
    </div>
  `,
  styles: `
    .head-btns { display: flex; gap: 8px; flex-wrap: wrap; }
    .active-tab { border-color: var(--accent-primary); background: var(--accent-primary-soft); color: var(--accent-primary); }
    .skewer-grid, .recipe-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(340px, 1fr)); gap: 14px; }
    .skw-card, .rec-card { padding: 16px; display: flex; flex-direction: column; gap: 12px; }
    .skw-card.closed { opacity: 0.85; }
    .skw-head { display: flex; justify-content: space-between; align-items: center; gap: 8px; }
    .skw-num { font-weight: 700; margin-right: 8px; }
    .skw-title { font-size: 15px; font-weight: 600; }
    .skw-bar { height: 10px; border-radius: 99px; background: var(--bg-canvas); overflow: hidden; border: 1px solid var(--border-subtle); }
    .skw-fill { height: 100%; background: var(--accent-primary); transition: width 0.25s ease; }
    .skw-bar-meta { display: flex; justify-content: space-between; font-size: 12px; color: var(--text-secondary); margin-top: 4px; }
    .skw-metrics { display: grid; grid-template-columns: repeat(auto-fit, minmax(110px, 1fr)); gap: 8px; padding-top: 8px; border-top: 1px solid var(--border-subtle); }
    .skw-metrics small { display: block; font-size: 11px; color: var(--text-muted); }
    .skw-metrics .neg strong { color: #b91c1c; }
    .rec-prices { display: flex; gap: 14px; flex-wrap: wrap; font-size: 13px; }
    .modal-bg { position: fixed; inset: 0; background: rgba(15,23,42,0.5); z-index: 60; }
    .modal-box { position: fixed; left: 50%; top: 50%; transform: translate(-50%, -50%); width: min(440px, calc(100vw - 24px)); max-height: 90vh; overflow-y: auto; background: var(--bg-surface); border-radius: 14px; padding: 20px; border: 1px solid var(--border-subtle); z-index: 61; display: flex; flex-direction: column; gap: 10px; }
    .modal-box.modal-wide { width: min(620px, calc(100vw - 24px)); }
    .modal-box h2 { margin: 0; font-size: 17px; }
    .two-inp { display: grid; grid-template-columns: 1fr 1fr; gap: 10px; }
    .ing-list { display: flex; flex-direction: column; gap: 8px; }
    .ing-row { display: grid; grid-template-columns: minmax(0, 1.5fr) 90px minmax(0, 1fr) 34px; gap: 6px; align-items: center; }
    .preview-box { padding: 10px; border-radius: 8px; background: var(--accent-primary-soft); color: #065f46; font-size: 14px; }
    .modal-actions { display: flex; justify-content: flex-end; gap: 8px; margin-top: 6px; }
  `,
})
export class SkewerRecipesComponent {
  readonly tenant = inject(TenantService);
  private readonly restApi = inject(RestaurantApiService);

  readonly tab = signal<'skewers' | 'recipes'>('skewers');
  readonly skewers = signal<SkewerBatch[]>([]);
  readonly recipes = signal<RecipeItem[]>([]);
  readonly candidates = signal<SkewerCandidate[]>([]);
  readonly menuProducts = signal<TerminalMenuItem[]>([]);
  readonly mountOpen = signal(false);
  readonly closeTarget = signal<SkewerBatch | null>(null);
  readonly recipeOpen = signal(false);
  readonly busy = signal(false);
  readonly msg = signal('');
  readonly err = signal('');
  readonly Number = Number;

  rawVariantId = '';
  cookedVariantId = '';
  rawWeightKg = '20';
  yieldPct = '72';
  actualLeftover = '0';
  scrapKg = '0.2';

  recipeProductId = '';
  recipeStation = 'doner';
  recipeDraft = signal<RecipeDraftRow[]>([]);

  constructor() {
    effect(() => {
      const b = this.tenant.activeBranch();
      if (!b) return;
      this.reload(b.id);
    });
  }

  rawCandidates(): SkewerCandidate[] {
    return this.candidates().filter((c) => c.product_type === 'ingredient');
  }

  cookedCandidates(): SkewerCandidate[] {
    return this.candidates().filter((c) => c.product_type === 'semi_finished');
  }

  previewCooked(): string {
    return computeSkewerPreview(this.rawWeightKg, this.yieldPct);
  }

  progressPct(s: SkewerBatch): number {
    const exp = Number(s.expected_cooked_kg);
    if (exp <= 0) return 0;
    return Math.min(100, Math.max(0, (Number(s.remaining_kg) / exp) * 100));
  }

  reload(branchId: string): void {
    this.restApi.getSkewers(branchId).subscribe({ next: (d) => this.skewers.set(d), error: () => undefined });
    this.restApi.getRecipes(branchId).subscribe({ next: (d) => this.recipes.set(d), error: () => undefined });
    this.restApi.getSkewerCandidates(branchId).subscribe({
      next: (d) => {
        this.candidates.set(d);
        if (!this.rawVariantId) this.rawVariantId = d.find((x) => x.product_type === 'ingredient')?.variant_id ?? '';
        if (!this.cookedVariantId) this.cookedVariantId = d.find((x) => x.product_type === 'semi_finished')?.variant_id ?? '';
      },
      error: () => undefined,
    });
    this.restApi.getCatalog({ branch_id: branchId, page_size: 100 }).subscribe({
      next: (res) => {
        const uniq = new Map<string, TerminalMenuItem>();
        for (const it of res.results) {
          if (!uniq.has(it.product_id)) uniq.set(it.product_id, it);
        }
        this.menuProducts.set(Array.from(uniq.values()));
        if (!this.recipeProductId && uniq.size > 0) {
          this.recipeProductId = Array.from(uniq.keys())[0];
        }
      },
      error: () => undefined,
    });
  }

  openRecipeModal(): void {
    const firstIng = this.candidates()[0]?.variant_id ?? '';
    this.recipeDraft.set(firstIng ? [{ ingredient_variant_id: firstIng, qty: '0.1000', applies_on_order_type: '' }] : []);
    this.recipeOpen.set(true);
  }

  addRecipeRow(): void {
    const firstIng = this.candidates()[0]?.variant_id ?? '';
    this.recipeDraft.update((list) => [...list, { ingredient_variant_id: firstIng, qty: '1.0000', applies_on_order_type: '' }]);
  }

  removeRecipeRow(idx: number): void {
    this.recipeDraft.update((list) => list.filter((_, i) => i !== idx));
  }

  submitRecipe(): void {
    const b = this.tenant.activeBranch();
    if (!b || !this.recipeProductId || this.recipeDraft().length === 0) return;
    this.busy.set(true);
    this.err.set('');
    this.restApi
      .createRecipe({
        branch_id: b.id,
        product_id: this.recipeProductId,
        prep_station: this.recipeStation,
        prep_time_sec: 180,
        lines: this.recipeDraft().map((r) => ({
          ingredient_variant_id: r.ingredient_variant_id,
          qty: r.qty,
          applies_on_order_type: r.applies_on_order_type || null,
        })),
      })
      .subscribe({
        next: (res) => {
          this.busy.set(false);
          this.recipeOpen.set(false);
          this.msg.set(`v${res.version} saved`);
          this.reload(b.id);
        },
        error: (e) => {
          this.err.set(String(e?.error?.detail ?? 'Error'));
          this.busy.set(false);
        },
      });
  }

  submitMount(): void {
    const b = this.tenant.activeBranch();
    if (!b || !this.rawVariantId || !this.cookedVariantId) return;
    this.busy.set(true);
    this.err.set('');
    this.restApi.mountSkewer({
      branch_id: b.id,
      raw_variant_id: this.rawVariantId,
      cooked_variant_id: this.cookedVariantId,
      raw_weight_kg: this.rawWeightKg,
      expected_yield_pct: this.yieldPct,
    }).subscribe({
      next: (res) => {
        this.busy.set(false);
        this.mountOpen.set(false);
        this.msg.set(`${res.number}: ${res.expected_cooked_kg} kg`);
        this.reload(b.id);
      },
      error: (e) => {
        this.err.set(String(e?.error?.detail ?? 'Error'));
        this.busy.set(false);
      },
    });
  }

  openCloseModal(s: SkewerBatch): void {
    this.closeTarget.set(s);
    this.actualLeftover = s.remaining_kg;
    this.scrapKg = '0.0';
  }

  submitClose(): void {
    const ct = this.closeTarget();
    const b = this.tenant.activeBranch();
    if (!ct || !b) return;
    this.busy.set(true);
    this.restApi.closeSkewer(ct.id, {
      actual_leftover_kg: this.actualLeftover,
      scrap_kg: this.scrapKg,
    }).subscribe({
      next: (res) => {
        this.busy.set(false);
        this.closeTarget.set(null);
        this.msg.set(`${res.number} closed · variance ${res.variance_kg} kg`);
        this.reload(b.id);
      },
      error: (e) => {
        this.err.set(String(e?.error?.detail ?? 'Error'));
        this.busy.set(false);
      },
    });
  }
}
