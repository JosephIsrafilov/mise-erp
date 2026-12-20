import { Component, effect, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import {
  LucideCheck,
  LucideInfo,
  LucideLayers,
  LucideLock,
  LucidePlus,
  LucideStore,
  LucideTrash,
  LucideUtensilsCrossed,
  LucideWrench,
} from '@lucide/angular';
import { TranslatePipe } from '@ngx-translate/core';

import { ApiService } from '../../core/api.service';
import { I18nService } from '../../core/i18n.service';
import {
  BusinessMode,
  CategoryConfig,
  IndustryTemplateMeta,
  ModeMeta,
} from '../../core/models';
import { TenantService } from '../../core/tenant.service';

@Component({
  selector: 'mise-business-profile',
  standalone: true,
  imports: [
    FormsModule,
    TranslatePipe,
    LucideStore,
    LucideUtensilsCrossed,
    LucideWrench,
    LucideLayers,
    LucideCheck,
    LucidePlus,
    LucideTrash,
    LucideLock,
    LucideInfo,
  ],
  template: `
    <div class="page fade-in">
      <div class="page-head">
        <div>
          <h1>{{ 'PROFILE.TITLE' | translate }}</h1>
          <p>{{ 'PROFILE.SUBTITLE' | translate }}</p>
        </div>
        <button
          type="button"
          class="mise-btn mise-btn-primary"
          data-testid="save-profile-btn"
          [disabled]="!canManageProfile() || saving()"
          (click)="saveProfile()"
        >
          <svg lucideCheck [size]="16"></svg>
          {{ (saving() ? 'PROFILE.SAVING' : 'PROFILE.SAVE_BTN') | translate }}
        </button>
      </div>

      @if (!canManageProfile()) {
        <div class="mise-alert mise-alert-warm" data-testid="profile-readonly-notice">
          <svg lucideLock [size]="16"></svg>
          <span>{{ 'PROFILE.READ_ONLY_NOTICE' | translate }}</span>
        </div>
      }

      @if (toastKey()) {
        <div class="mise-alert mise-alert-success" data-testid="profile-saved-toast">
          <svg lucideCheck [size]="16"></svg>
          <span>{{ toastKey() | translate }}</span>
        </div>
      }

      @if (errorKey()) {
        <div class="mise-alert mise-alert-danger">
          <svg lucideInfo [size]="16"></svg>
          <span>{{ errorKey() | translate }}</span>
        </div>
      }

      <section class="mise-card">
        <h2>{{ 'PROFILE.MODE_SECTION' | translate }}</h2>
        <div class="mode-grid">
          @for (mode of modes(); track mode.code) {
            <button
              type="button"
              class="mode-card"
              [class.selected]="selectedMode() === mode.code"
              [disabled]="!canManageProfile()"
              [attr.data-testid]="'mode-card-' + mode.code"
              (click)="selectMode(mode.code)"
            >
              <div class="mode-icon">
                @switch (mode.code) {
                  @case ('retail') { <svg lucideStore [size]="20"></svg> }
                  @case ('restaurant') { <svg lucideUtensilsCrossed [size]="20"></svg> }
                  @case ('services') { <svg lucideWrench [size]="20"></svg> }
                  @default { <svg lucideLayers [size]="20"></svg> }
                }
              </div>
              <div class="mode-title">{{ i18n.pick(mode.labels, mode.code) }}</div>
              <div class="mode-desc">{{ i18n.pick(mode.description) }}</div>
            </button>
          }
        </div>
      </section>

      <section class="mise-card">
        <div class="section-head">
          <h2>{{ 'PROFILE.TEMPLATE_SECTION' | translate }}</h2>
          <label class="checkbox-inline">
            <input type="checkbox" [disabled]="!canManageProfile()" [(ngModel)]="applyDefaults" />
            <span>{{ 'PROFILE.APPLY_DEFAULTS' | translate }}</span>
          </label>
        </div>

        <div class="tmpl-grid">
          @for (tmpl of templates(); track tmpl.code) {
            <button
              type="button"
              class="tmpl-card"
              [class.selected]="selectedTemplate() === tmpl.code"
              [disabled]="!canManageProfile()"
              [attr.data-testid]="'tmpl-card-' + tmpl.code"
              (click)="selectTemplate(tmpl)"
            >
              <span class="tmpl-name">{{ i18n.pick(tmpl.labels, tmpl.code) }}</span>
              <span class="mise-badge mise-badge-neutral">{{ 'MODES.' + tmpl.recommended_mode | translate }}</span>
            </button>
          }
        </div>
      </section>

      <section class="mise-card">
        <h2>{{ 'PROFILE.FLAGS_SECTION' | translate }}</h2>
        <div class="flags-grid">
          @for (flag of flagKeys; track flag) {
            <label class="flag-item" [class.disabled]="!canManageProfile()">
              <input
                type="checkbox"
                [disabled]="!canManageProfile()"
                [checked]="featureFlags()[flag] === true"
                [attr.data-testid]="'flag-' + flag"
                (change)="toggleFlag(flag, $event)"
              />
              <span>{{ 'PROFILE.FLAGS.' + flag | translate }}</span>
            </label>
          }
        </div>
      </section>

      <section class="mise-card">
        <div class="section-head">
          <div>
            <h2>{{ 'PROFILE.CATEGORIES_SECTION' | translate }}</h2>
            <p class="section-sub">{{ 'PROFILE.CATEGORIES_HINT' | translate }}</p>
          </div>
        </div>

        <div class="cat-chips">
          @for (cat of categories(); track cat.id) {
            <div class="cat-chip" [attr.data-testid]="'category-item-' + cat.code">
              <div>
                <strong>{{ i18n.pick(cat.name_i18n, cat.code) }}</strong>
                <span class="mono chip-code">{{ cat.code }}</span>
              </div>
              @if (canManageCategories()) {
                <button
                  type="button"
                  class="icon-del"
                  [title]="'PROFILE.CAT_DELETE' | translate"
                  (click)="removeCategory(cat.id)"
                >
                  <svg lucideTrash [size]="14"></svg>
                </button>
              }
            </div>
          }
        </div>

        @if (canManageCategories()) {
          <form class="add-cat-form" data-testid="add-category-form" (ngSubmit)="addCategory()">
            <input
              class="mise-input"
              name="catCode"
              required
              data-testid="cat-code-input"
              [placeholder]="'PROFILE.CAT_CODE' | translate"
              [(ngModel)]="newCatCode"
            />
            <input
              class="mise-input"
              name="catRu"
              required
              data-testid="cat-ru-input"
              [placeholder]="'PROFILE.CAT_NAME_RU' | translate"
              [(ngModel)]="newCatRu"
            />
            <input
              class="mise-input"
              name="catAz"
              data-testid="cat-az-input"
              [placeholder]="'PROFILE.CAT_NAME_AZ' | translate"
              [(ngModel)]="newCatAz"
            />
            <input
              class="mise-input"
              name="catEn"
              data-testid="cat-en-input"
              [placeholder]="'PROFILE.CAT_NAME_EN' | translate"
              [(ngModel)]="newCatEn"
            />
            <select class="mise-select" name="catMode" [(ngModel)]="newCatMode">
              <option value="retail">{{ 'MODES.retail' | translate }}</option>
              <option value="restaurant">{{ 'MODES.restaurant' | translate }}</option>
              <option value="services">{{ 'MODES.services' | translate }}</option>
              <option value="hybrid">{{ 'MODES.hybrid' | translate }}</option>
            </select>
            <button type="submit" class="mise-btn mise-btn-secondary" data-testid="cat-add-btn">
              <svg lucidePlus [size]="15"></svg>
              {{ 'PROFILE.CAT_ADD_BTN' | translate }}
            </button>
          </form>
        }
      </section>
    </div>
  `,
  styles: `
    .page {
      display: flex;
      flex-direction: column;
      gap: 18px;
    }

    .page-head {
      display: flex;
      align-items: flex-end;
      justify-content: space-between;
      gap: 16px;
      flex-wrap: wrap;
    }

    .page-head h1 {
      font-size: 26px;
      margin-bottom: 4px;
    }

    .page-head p {
      margin: 0;
      color: var(--text-secondary);
    }

    h2 {
      font-size: 16px;
      margin-bottom: 14px;
    }

    .section-head {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 12px;
      flex-wrap: wrap;
      margin-bottom: 14px;
    }

    .section-head h2 {
      margin-bottom: 0;
    }

    .section-sub {
      margin: 4px 0 0;
      color: var(--text-secondary);
      font-size: 13px;
    }

    .checkbox-inline {
      display: inline-flex;
      align-items: center;
      gap: 7px;
      font-size: 12.5px;
      color: var(--text-secondary);
      cursor: pointer;
    }

    .mode-grid {
      display: grid;
      grid-template-columns: repeat(auto-fit, minmax(210px, 1fr));
      gap: 12px;
    }

    .mode-card {
      text-align: left;
      background: var(--bg-canvas);
      border: 1.5px solid var(--border-subtle);
      border-radius: 12px;
      padding: 16px;
      cursor: pointer;
      display: flex;
      flex-direction: column;
      gap: 7px;
      transition: border-color var(--transition-fast), background var(--transition-fast);
    }

    .mode-card:hover:not(:disabled) {
      border-color: var(--border-strong);
    }

    .mode-card.selected {
      border-color: var(--accent-primary);
      background: var(--accent-primary-soft);
    }

    .mode-card:disabled {
      cursor: not-allowed;
      opacity: 0.72;
    }

    .mode-icon {
      color: var(--accent-primary);
    }

    .mode-title {
      font-family: var(--font-display);
      font-size: 15.5px;
      font-weight: 700;
      color: var(--text-primary);
    }

    .mode-desc {
      font-size: 12.5px;
      color: var(--text-secondary);
      line-height: 1.4;
    }

    .tmpl-grid {
      display: grid;
      grid-template-columns: repeat(auto-fill, minmax(195px, 1fr));
      gap: 10px;
    }

    .tmpl-card {
      display: flex;
      flex-direction: column;
      align-items: flex-start;
      gap: 8px;
      padding: 12px 14px;
      border-radius: 10px;
      border: 1.5px solid var(--border-subtle);
      background: var(--bg-surface);
      cursor: pointer;
      text-align: left;
    }

    .tmpl-card.selected {
      border-color: var(--accent-primary);
      background: var(--accent-primary-soft);
    }

    .tmpl-card:disabled {
      cursor: not-allowed;
      opacity: 0.75;
    }

    .tmpl-name {
      font-weight: 600;
      font-size: 13.5px;
      color: var(--text-primary);
    }

    .flags-grid {
      display: grid;
      grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
      gap: 10px;
    }

    .flag-item {
      display: flex;
      align-items: center;
      gap: 10px;
      padding: 10px 12px;
      border-radius: 8px;
      border: 1px solid var(--border-subtle);
      background: var(--bg-canvas);
      cursor: pointer;
      font-weight: 500;
    }

    .flag-item.disabled {
      opacity: 0.68;
      cursor: not-allowed;
    }

    .cat-chips {
      display: flex;
      flex-wrap: wrap;
      gap: 10px;
      margin-bottom: 16px;
    }

    .cat-chip {
      display: inline-flex;
      align-items: center;
      gap: 10px;
      padding: 8px 12px;
      border-radius: 8px;
      border: 1px solid var(--border-subtle);
      background: var(--bg-canvas);
    }

    .chip-code {
      display: block;
      font-size: 11px;
      color: var(--text-muted);
    }

    .icon-del {
      border: none;
      background: transparent;
      color: var(--text-muted);
      cursor: pointer;
      padding: 4px;
      border-radius: 4px;
    }

    .icon-del:hover {
      color: var(--accent-danger);
      background: var(--accent-danger-soft);
    }

    .add-cat-form {
      display: grid;
      grid-template-columns: repeat(auto-fit, minmax(150px, 1fr));
      gap: 10px;
      padding-top: 14px;
      border-top: 1px solid var(--border-subtle);
    }
  `,
})
export class BusinessProfileComponent {
  private readonly api = inject(ApiService);
  readonly tenant = inject(TenantService);
  readonly i18n = inject(I18nService);

  readonly modes = signal<ModeMeta[]>([]);
  readonly templates = signal<IndustryTemplateMeta[]>([]);
  readonly categories = signal<CategoryConfig[]>([]);

  readonly selectedMode = signal<BusinessMode>('retail');
  readonly selectedTemplate = signal<string>('general_store');
  readonly featureFlags = signal<Record<string, boolean>>({});
  readonly saving = signal(false);
  readonly toastKey = signal('');
  readonly errorKey = signal('');

  readonly flagKeys = [
    'barcodes',
    'variants',
    'tables',
    'appointments',
    'serial_numbers',
    'expiry_dates',
  ];

  applyDefaults = false;
  private lastLoadedBranchId = '';
  newCatCode = '';
  newCatRu = '';
  newCatAz = '';
  newCatEn = '';
  newCatMode: BusinessMode = 'retail';

  canManageProfile(): boolean {
    return this.tenant.hasPermission('profile.manage');
  }

  canManageCategories(): boolean {
    return this.tenant.hasPermission('category.manage');
  }

  constructor() {
    this.api.getTemplates().subscribe({
      next: (reg) => {
        this.modes.set(reg.modes);
        this.templates.set(reg.templates);
      },
    });

    effect(() => {
      const branch = this.tenant.activeBranch();
      if (!branch || branch.id === this.lastLoadedBranchId) return;
      this.lastLoadedBranchId = branch.id;
      this.toastKey.set('');
      this.errorKey.set('');
      this.api.getBranchProfile(branch.id).subscribe({
        next: (profile) => {
          this.selectedMode.set(profile.mode);
          this.selectedTemplate.set(profile.template_code);
          this.featureFlags.set({ ...profile.feature_flags });
          this.newCatMode = profile.mode;
        },
      });
      this.loadCategories(branch.id);
    });
  }

  private loadCategories(branchId: string): void {
    this.api.getCategories(branchId).subscribe({
      next: (items) => this.categories.set(items),
    });
  }

  selectMode(mode: BusinessMode): void {
    this.selectedMode.set(mode);
  }

  selectTemplate(tmpl: IndustryTemplateMeta): void {
    this.selectedTemplate.set(tmpl.code);
    if (this.applyDefaults) {
      this.selectedMode.set(tmpl.recommended_mode);
      this.featureFlags.set({ ...tmpl.feature_flags });
    }
  }

  toggleFlag(flag: string, event: Event): void {
    const checked = (event.target as HTMLInputElement).checked;
    this.featureFlags.update((curr) => ({ ...curr, [flag]: checked }));
  }

  saveProfile(): void {
    const branch = this.tenant.activeBranch();
    if (!branch) return;
    this.saving.set(true);
    this.toastKey.set('');
    this.errorKey.set('');

    this.api
      .updateBranchProfile(branch.id, {
        mode: this.selectedMode(),
        template_code: this.selectedTemplate(),
        feature_flags: this.featureFlags(),
        apply_template_defaults: this.applyDefaults,
      })
      .subscribe({
        next: (updated) => {
          this.saving.set(false);
          this.selectedMode.set(updated.mode);
          this.selectedTemplate.set(updated.template_code);
          this.featureFlags.set({ ...updated.feature_flags });
          this.tenant.patchBranchProfileLocal(branch.id, {
            id: updated.id,
            mode: updated.mode,
            enabled_modes: updated.enabled_modes,
            template_code: updated.template_code,
            template_labels: updated.template_labels,
            feature_flags: updated.feature_flags,
          });
          this.toastKey.set('PROFILE.SAVED_MSG');
        },
        error: () => {
          this.saving.set(false);
          this.errorKey.set('PROFILE.ERROR_MSG');
        },
      });
  }

  addCategory(): void {
    const branch = this.tenant.activeBranch();
    if (!branch || !this.newCatCode.trim() || !this.newCatRu.trim()) return;
    this.errorKey.set('');
    this.api
      .createCategory({
        branch: branch.id,
        code: this.newCatCode.trim().toLowerCase().replace(/\s+/g, '_'),
        name_i18n: {
          ru: this.newCatRu.trim(),
          az: this.newCatAz.trim() || this.newCatRu.trim(),
          en: this.newCatEn.trim() || this.newCatRu.trim(),
        },
        applies_to_mode: this.newCatMode,
      })
      .subscribe({
        next: () => {
          this.newCatCode = '';
          this.newCatRu = '';
          this.newCatAz = '';
          this.newCatEn = '';
          this.loadCategories(branch.id);
          this.toastKey.set('PROFILE.CAT_ADDED_MSG');
        },
        error: () => {
          this.errorKey.set('COMMON.ERROR_GENERIC');
        },
      });
  }

  removeCategory(categoryId: string): void {
    const branch = this.tenant.activeBranch();
    if (!branch) return;
    this.api.deleteCategory(categoryId).subscribe({
      next: () => this.loadCategories(branch.id),
      error: () => this.errorKey.set('COMMON.ERROR_GENERIC'),
    });
  }
}
