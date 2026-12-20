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
    <div class="page fade-in">
      <div class="page-head">
        <h1>{{ 'SETTINGS.TITLE' | translate }}</h1>
        <p>{{ 'SETTINGS.SUBTITLE' | translate }}</p>
      </div>

      <div class="split-grid">
        <section class="mise-card">
          <h2>{{ 'SETTINGS.PROFILE_SECTION' | translate }}</h2>
          @if (profileMsgKey()) {
            <div class="mise-alert mise-alert-success" data-testid="settings-saved-toast">
              <svg lucideCheck [size]="16"></svg>
              <span>{{ profileMsgKey() | translate }}</span>
            </div>
          }
          <form class="form" (ngSubmit)="saveProfile()">
            <div>
              <label class="mise-label">{{ 'SETTINGS.EMAIL' | translate }}</label>
              <input class="mise-input" [value]="auth.currentUser()?.email || ''" disabled />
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
          <h2>
            <svg lucideKeyRound [size]="16"></svg>
            {{ 'SETTINGS.PASSWORD_SECTION' | translate }}
          </h2>
          @if (pwMsgKey()) {
            <div class="mise-alert mise-alert-success">
              <svg lucideCheck [size]="16"></svg>
              <span>{{ pwMsgKey() | translate }}</span>
            </div>
          }
          @if (pwErrKey()) {
            <div class="mise-alert mise-alert-danger">
              <svg lucideInfo [size]="16"></svg>
              <span>{{ pwErrKey() | translate }}</span>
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

      <section class="mise-card">
        <h2>
          <svg lucideShieldCheck [size]="17"></svg>
          {{ 'SETTINGS.PERMISSIONS_SECTION' | translate }}
        </h2>
        <div class="perm-grid">
          @for (perm of activePermissionList(); track perm) {
            <span class="mise-badge mise-badge-teal mono">{{ perm }}</span>
          }
        </div>
      </section>
    </div>
  `,
  styles: `
    .page {
      display: flex;
      flex-direction: column;
      gap: 18px;
    }

    .page-head h1 {
      font-size: 26px;
      margin-bottom: 4px;
    }

    .page-head p {
      margin: 0;
      color: var(--text-secondary);
    }

    .split-grid {
      display: grid;
      grid-template-columns: repeat(auto-fit, minmax(320px, 1fr));
      gap: 16px;
    }

    h2 {
      font-size: 16px;
      display: inline-flex;
      align-items: center;
      gap: 8px;
      margin-bottom: 14px;
    }

    .form {
      display: flex;
      flex-direction: column;
      gap: 14px;
      margin-top: 10px;
    }

    .perm-grid {
      display: flex;
      flex-wrap: wrap;
      gap: 8px;
    }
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
