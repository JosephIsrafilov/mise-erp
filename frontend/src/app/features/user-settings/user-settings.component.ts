import { Component, effect, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { LucideCheck, LucideInfo, LucideKeyRound, LucideShieldCheck } from '@lucide/angular';
import { TranslatePipe } from '@ngx-translate/core';

import { AuthService } from '../../core/auth.service';
import { LangCode } from '../../core/models';
import { TenantService } from '../../core/tenant.service';

@Component({
  selector: 'mise-user-settings',
  standalone: true,
  imports: [FormsModule, TranslatePipe, LucideCheck, LucideInfo, LucideKeyRound, LucideShieldCheck],
  template: `
    <div class="erp-page fade-in">
      <div class="erp-header">
        <div>
          <h1>{{ 'SETTINGS.TITLE' | translate }}</h1>
          <p>{{ 'SETTINGS.SUBTITLE' | translate }}</p>
        </div>
      </div>

      <div class="split-grid">
        <section class="mise-card">
          <h2>{{ 'SETTINGS.PROFILE_SECTION' | translate }}</h2>
          @if (profileMsgKey()) {
            <div class="mise-alert mise-alert-success" role="status" data-testid="settings-saved-toast">
              <div class="mise-alert-body">
                <svg lucideCheck [size]="16" style="flex-shrink:0;margin-top:1px"></svg>
                <span>{{ profileMsgKey() | translate }}</span>
              </div>
            </div>
          }
          <form class="form" (ngSubmit)="saveProfile()">
            <div>
              <label class="mise-label" for="s-email">{{ 'SETTINGS.EMAIL' | translate }}</label>
              <input id="s-email" class="mise-input" [value]="auth.currentUser()?.email || ''" disabled />
            </div>
            <div>
              <label class="mise-label" for="fullName">{{ 'SETTINGS.FULL_NAME' | translate }}</label>
              <input
                id="fullName"
                name="fullName"
                class="mise-input"
                required
                data-testid="settings-fullname"
                [(ngModel)]="fullName"
              />
            </div>
            <div>
              <label class="mise-label" for="prefLang">{{ 'SETTINGS.PREFERRED_LANG' | translate }}</label>
              <select
                id="prefLang"
                name="prefLang"
                class="mise-select"
                data-testid="settings-lang"
                [(ngModel)]="preferredLang"
              >
                <option value="ru">Русский (RU)</option>
                <option value="az">Azərbaycanca (AZ)</option>
                <option value="en">English (EN)</option>
              </select>
            </div>
            <button type="submit" class="mise-btn mise-btn-primary" data-testid="settings-save-btn">
              {{ 'SETTINGS.SAVE_BTN' | translate }}
            </button>
          </form>
        </section>

        <section class="mise-card">
          <h2 style="display:inline-flex;align-items:center;gap:8px;">
            <svg lucideKeyRound [size]="16"></svg>
            {{ 'SETTINGS.PASSWORD_SECTION' | translate }}
          </h2>
          @if (pwMsgKey()) {
            <div class="mise-alert mise-alert-success" role="status">
              <div class="mise-alert-body">
                <svg lucideCheck [size]="16" style="flex-shrink:0;margin-top:1px"></svg>
                <span>{{ pwMsgKey() | translate }}</span>
              </div>
            </div>
          }
          @if (pwErrKey()) {
            <div class="mise-alert mise-alert-danger" role="alert">
              <div class="mise-alert-body">
                <svg lucideInfo [size]="16" style="flex-shrink:0;margin-top:1px"></svg>
                <span>{{ pwErrKey() | translate }}</span>
              </div>
            </div>
          }
          <form class="form" (ngSubmit)="updatePassword()">
            <div>
              <label class="mise-label" for="curPw">{{ 'SETTINGS.CURRENT_PW' | translate }}</label>
              <input id="curPw" name="curPw" type="password" class="mise-input" required [(ngModel)]="currentPassword" />
            </div>
            <div>
              <label class="mise-label" for="newPw">{{ 'SETTINGS.NEW_PW' | translate }}</label>
              <input id="newPw" name="newPw" type="password" class="mise-input" minlength="8" required [(ngModel)]="newPassword" />
            </div>
            <button type="submit" class="mise-btn mise-btn-secondary">
              {{ 'SETTINGS.CHANGE_PW_BTN' | translate }}
            </button>
          </form>
        </section>
      </div>

      <!-- Technical permission diagnostics strictly for administrators -->
      @if (tenant.hasPermission('admin.settings')) {
        <section class="mise-card">
          <details>
            <summary class="diag-summary">
              <svg lucideShieldCheck [size]="16"></svg>
              <span>{{ 'SETTINGS.DIAG_SECTION' | translate }}</span>
            </summary>
            <div class="perm-grid">
              @for (perm of activePermissionList(); track perm) {
                <span class="mise-badge mise-badge-teal mono">{{ perm }}</span>
              }
            </div>
          </details>
        </section>
      }
    </div>
  `,
  styles: `
    .split-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(300px, 1fr)); gap: 16px; }
    h2 { margin-bottom: 12px; }
    .form { display: flex; flex-direction: column; gap: 14px; margin-top: 8px; }
    .diag-summary { display: inline-flex; align-items: center; gap: 8px; cursor: pointer; font-weight: 600; color: var(--text-primary); }
    .perm-grid { display: flex; flex-wrap: wrap; gap: 8px; margin-top: 12px; }
  `,
})
export class UserSettingsComponent {
  readonly auth = inject(AuthService);
  readonly tenant = inject(TenantService);

  fullName = '';
  preferredLang: LangCode = 'ru';
  currentPassword = '';
  newPassword = '';

  readonly profileMsgKey = signal('');
  readonly pwMsgKey = signal('');
  readonly pwErrKey = signal('');

  constructor() {
    effect(() => {
      const user = this.auth.currentUser();
      if (user) {
        this.fullName = user.full_name;
        this.preferredLang = user.preferred_language;
      }
    });
  }

  activePermissionList(): string[] {
    return Array.from(this.tenant.activePermissions()).sort();
  }

  saveProfile(): void {
    if (!this.fullName.trim()) return;
    this.profileMsgKey.set('');
    this.auth
      .updateProfile({ full_name: this.fullName.trim(), preferred_language: this.preferredLang })
      .subscribe({
        next: () => this.profileMsgKey.set('SETTINGS.SAVED_MSG'),
      });
  }

  updatePassword(): void {
    this.pwMsgKey.set('');
    this.pwErrKey.set('');
    if (!this.currentPassword || this.newPassword.length < 8) {
      this.pwErrKey.set('SETTINGS.PW_ERROR_MSG');
      return;
    }
    this.auth.changePassword(this.currentPassword, this.newPassword).subscribe({
      next: () => {
        this.currentPassword = '';
        this.newPassword = '';
        this.pwMsgKey.set('SETTINGS.PW_SAVED_MSG');
      },
      error: () => {
        this.pwErrKey.set('SETTINGS.PW_ERROR_MSG');
      },
    });
  }
}
