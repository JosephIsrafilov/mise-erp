import { Component, OnDestroy, computed, effect, inject, signal } from '@angular/core';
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
    <div class="erp-page fade-in">
      <div class="erp-header">
        <div>
          <h1>{{ 'PROFILE.TITLE' | translate }}</h1>
          <p>{{ 'PROFILE.SUBTITLE' | translate }}</p>
        </div>
        <button
          type="button"
          class="mise-btn mise-btn-primary erp-btn-sm"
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
          <div class="mise-alert-body">
            <svg lucideLock [size]="16" style="flex-shrink:0;margin-top:1px"></svg>
            <span>{{ 'PROFILE.READ_ONLY_NOTICE' | translate }}</span>
          </div>
        </div>
      }

      @if (toastKey()) {
        <div class="mise-alert mise-alert-success" role="status" data-testid="profile-saved-toast">
          <div class="mise-alert-body">
            <svg lucideCheck [size]="16" style="flex-shrink:0;margin-top:1px"></svg>
            <span>{{ toastKey() | translate }}</span>
          </div>
        </div>
      }

      @if (errorKey()) {
        <div class="mise-alert mise-alert-danger" role="alert">
          <div class="mise-alert-body">
            <svg lucideInfo [size]="16" style="flex-shrink:0;margin-top:1px"></svg>
            <span>{{ errorKey() | translate }}</span>
          </div>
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
              <div class="mode-title">{{ 'MODES.' + mode.code | translate }}</div>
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

      @if (canManageProfile()) {
        <section class="mise-card preview-card" [class.has-changes]="hasPendingChanges()" data-testid="profile-preview-changes">
          <h2>{{ 'PROFILE.PREVIEW_TITLE' | translate }}</h2>
          @if (!hasPendingChanges()) {
            <p class="section-sub">{{ 'PROFILE.PREVIEW_EMPTY' | translate }}</p>
          } @else {
            <ul class="preview-list">
              @if (selectedMode() !== initialMode()) {
                <li>
                  <strong>{{ 'PROFILE.PREVIEW_MODE' | translate }}:</strong>
                  {{ 'MODES.' + initialMode() | translate }} → <strong>{{ 'MODES.' + selectedMode() | translate }}</strong>
                </li>
              }
              @if (selectedTemplate() !== initialTemplate()) {
                <li>
                  <strong>{{ 'PROFILE.PREVIEW_TEMPLATE' | translate }}:</strong>
                  {{ templateLabel(initialTemplate()) }} → <strong>{{ templateLabel(selectedTemplate()) }}</strong>
                </li>
              }
              @if (changedFlags().length > 0) {
                <li>
                  <strong>{{ 'PROFILE.PREVIEW_FLAGS' | translate }}:</strong>
                  @for (cf of changedFlags(); track cf; let last = $last) {
                    <span>{{ 'PROFILE.FLAGS.' + cf | translate }} ({{ featureFlags()[cf] ? ('COMMON.YES' | translate) : ('COMMON.NO' | translate) }}){{ last ? '' : ', ' }}</span>
                  }
                </li>
              }
            </ul>
          }
        </section>
      }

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
                  [attr.aria-label]="'PROFILE.CAT_DELETE' | translate"
                  (click)="removeCategory(cat.id)"
                >
                  <svg lucideTrash [size]="15"></svg>
                </button>
              }
            </div>
          }
        </div>

        @if (canManageCategories()) {
          <form class="add-cat-form" data-testid="add-category-form" (ngSubmit)="addCategory()">
            <input class="mise-input" name="catCode" required data-testid="cat-code-input" [placeholder]="'PROFILE.CAT_CODE' | translate" [(ngModel)]="newCatCode" />
            <input class="mise-input" name="catRu" required data-testid="cat-ru-input" [placeholder]="'PROFILE.CAT_NAME_RU' | translate" [(ngModel)]="newCatRu" />
            <input class="mise-input" name="catAz" data-testid="cat-az-input" [placeholder]="'PROFILE.CAT_NAME_AZ' | translate" [(ngModel)]="newCatAz" />
            <input class="mise-input" name="catEn" data-testid="cat-en-input" [placeholder]="'PROFILE.CAT_NAME_EN' | translate" [(ngModel)]="newCatEn" />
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
    h2 { margin-bottom: 12px; }
    .section-head {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 12px;
      flex-wrap: wrap;
      margin-bottom: 12px;
    }
    .section-head h2 { margin-bottom: 0; }
    .section-sub { margin: 4px 0 0; color: var(--text-secondary); font-size: 13px; }
    .checkbox-inline { display: inline-flex; align-items: center; gap: 8px; font-size: 13px; color: var(--text-secondary); cursor: pointer; }

    /* Desktop 4x1, Tablet 2x2 (avoids 3+1 orphan row), Phone 1x4 or 2x2 */
    .mode-grid {
      display: grid;
      grid-template-columns: repeat(4, minmax(0, 1fr));
      gap: 12px;
    }

    @media (max-width: 1279px) {
      .mode-grid {
        grid-template-columns: repeat(2, minmax(0, 1fr));
      }
    }

    @media (max-width: 479px) {
      .mode-grid {
        grid-template-columns: 1fr;
      }
    }

    .mode-card {
      text-align: left;
      background: var(--bg-canvas);
      border: 1px solid var(--border-subtle);
      border-radius: var(--radius-md);
      padding: 16px;
      cursor: pointer;
      display: flex;
      flex-direction: column;
      gap: 8px;
      transition: border-color var(--transition-fast), background var(--transition-fast);
    }
    .mode-card:hover:not(:disabled) { border-color: var(--border-strong); }
    .mode-card.selected { border-color: var(--accent-primary); box-shadow: inset 0 0 0 1px var(--accent-primary); background: var(--accent-primary-soft); }
    .mode-card:disabled { cursor: not-allowed; opacity: 0.72; }
    .mode-icon { color: var(--accent-primary); }
    .mode-title { font-size: 15px; font-weight: 600; color: var(--text-primary); }
    .mode-desc { font-size: 12.5px; color: var(--text-secondary); line-height: 18px; }

    .tmpl-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(180px, 1fr)); gap: 10px; }
    .tmpl-card { display: flex; flex-direction: column; align-items: flex-start; gap: 8px; padding: 12px; border-radius: var(--radius-sm); border: 1px solid var(--border-subtle); background: var(--bg-surface); cursor: pointer; text-align: left; }
    .tmpl-card.selected { border-color: var(--accent-primary); box-shadow: inset 0 0 0 1px var(--accent-primary); background: var(--accent-primary-soft); }
    .tmpl-card:disabled { cursor: not-allowed; opacity: 0.75; }
    .tmpl-name { font-weight: 600; font-size: 14px; color: var(--text-primary); }

    .flags-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(220px, 1fr)); gap: 8px; }
    .flag-item { display: flex; align-items: center; gap: 10px; min-height: 44px; padding: 8px 12px; border-radius: var(--radius-sm); border: 1px solid var(--border-subtle); background: var(--bg-canvas); cursor: pointer; font-weight: 500; }
    .flag-item.disabled { opacity: 0.68; cursor: not-allowed; }

    .preview-card.has-changes { border-color: var(--accent-primary); background: #f4faf8; }
    .preview-list { margin: 0; padding-left: 18px; display: flex; flex-direction: column; gap: 4px; font-size: 13px; }

    .cat-chips { display: flex; flex-wrap: wrap; gap: 8px; margin-bottom: 16px; }
    .cat-chip { display: inline-flex; align-items: center; gap: 10px; padding: 8px 12px; border-radius: var(--radius-sm); border: 1px solid var(--border-subtle); background: var(--bg-canvas); }
    .chip-code { display: block; font-size: 11px; color: var(--text-secondary); }
    .icon-del { border: none; background: transparent; color: var(--text-secondary); cursor: pointer; min-width: 32px; min-height: 32px; border-radius: 6px; display: inline-grid; place-items: center; }
    .icon-del:hover { color: var(--accent-danger); background: var(--accent-danger-soft); }
    .add-cat-form { display: grid; grid-template-columns: repeat(auto-fit, minmax(150px, 1fr)); gap: 10px; padding-top: 16px; border-top: 1px solid var(--border-subtle); }
  `,
})
export class BusinessProfileComponent implements OnDestroy {
  private readonly api = inject(ApiService);
  readonly tenant = inject(TenantService);
  readonly i18n = inject(I18nService);

  readonly modes = signal<ModeMeta[]>([]);
  readonly templates = signal<IndustryTemplateMeta[]>([]);
  readonly categories = signal<CategoryConfig[]>([]);

  readonly initialMode = signal<BusinessMode>('retail');
  readonly initialTemplate = signal<string>('general_store');
  readonly initialFlags = signal<Record<string, boolean>>({});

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

  readonly changedFlags = computed(() =>
    this.flagKeys.filter((k) => Boolean(this.featureFlags()[k]) !== Boolean(this.initialFlags()[k]))
  );

  readonly hasPendingChanges = computed(
    () =>
      this.selectedMode() !== this.initialMode() ||
      this.selectedTemplate() !== this.initialTemplate() ||
      this.changedFlags().length > 0
  );

  applyDefaults = false;
  private lastLoadedBranchId = '';
  private readonly removeGuard: () => void;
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
    this.removeGuard = this.tenant.registerSwitchGuard({
      allowSwitch: () => {
        if (!this.canManageProfile() || !this.hasPendingChanges()) return true;
        const l = this.i18n.currentLang();
        const msg =
          l === 'az'
            ? 'Yadda saxlanmamış profil dəyişiklikləri var. Yenə də filialı dəyişmək istəyirsiniz?'
            : l === 'en'
              ? 'You have unsaved profile changes. Switch branch anyway?'
              : 'Есть несохранённые изменения профиля. Переключить филиал без сохранения?';
        return typeof window !== 'undefined' ? window.confirm(msg) : true;
      },
    });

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
      const expectedBranchId = branch.id;
      this.toastKey.set('');
      this.errorKey.set('');
      this.api.getBranchProfile(branch.id).subscribe({
        next: (profile) => {
          if (this.tenant.activeBranch()?.id !== expectedBranchId) return;
          this.initialMode.set(profile.mode);
          this.initialTemplate.set(profile.template_code);
          this.initialFlags.set({ ...profile.feature_flags });
          this.selectedMode.set(profile.mode);
          this.selectedTemplate.set(profile.template_code);
          this.featureFlags.set({ ...profile.feature_flags });
          this.newCatMode = profile.mode;
        },
      });
      this.loadCategories(branch.id);
    });
  }

  ngOnDestroy(): void {
    this.removeGuard();
  }

  templateLabel(code: string): string {
    const t = this.templates().find((x) => x.code === code);
    return t ? this.i18n.pick(t.labels, code) : code;
  }

  private loadCategories(branchId: string): void {
    this.api.getCategories(branchId).subscribe({
      next: (items) => {
        if (this.tenant.activeBranch()?.id === branchId) {
          this.categories.set(items);
        }
      },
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
    if (!branch || this.saving()) return;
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
          this.initialMode.set(updated.mode);
          this.initialTemplate.set(updated.template_code);
          this.initialFlags.set({ ...updated.feature_flags });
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
