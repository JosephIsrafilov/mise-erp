import { Component, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { Router, RouterLink } from '@angular/router';
import { LucideGlobe, LucideInfo } from '@lucide/angular';
import { TranslatePipe } from '@ngx-translate/core';

import { environment } from '../../../environments/environment';
import { AuthService } from '../../core/auth.service';
import { I18nService } from '../../core/i18n.service';
import { LangCode } from '../../core/models';
import { DEVICE_TOKEN_KEY } from '../../core/restaurant-api.service';

@Component({
  selector: 'mise-login',
  standalone: true,
  imports: [FormsModule, RouterLink, TranslatePipe, LucideGlobe, LucideInfo],
  template: `
    <div class="login-page">
      <section class="hero-panel" [class.has-demo]="demoMode">
        <div class="hero-top">
          <div class="logo-row">
            <svg viewBox="0 0 32 32" width="32" height="32" fill="none" aria-hidden="true">
              <rect x="2" y="2" width="28" height="28" rx="8" fill="#0E7C66" />
              <path d="M8 22V11L13.5 17.5L16 14.5L18.5 17.5L24 11V22" stroke="#F7F5F0" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" />
            </svg>
            <span class="logo-wordmark">Mise</span>
          </div>
        </div>

        <div class="hero-copy">
          <h1>{{ 'LOGIN.TITLE' | translate }}</h1>
          <p>{{ 'LOGIN.SUBTITLE' | translate }}</p>
        </div>

        @if (demoMode) {
          <div class="demo-legend" data-testid="login-demo-legend">
            <div class="legend-title">{{ 'LOGIN.DEMO_TITLE' | translate }}</div>
            <p class="legend-note">{{ 'LOGIN.DEMO_NOTE' | translate }}</p>
            <ul>
              <li><span class="mono">owner&#64;mise.az</span> — {{ 'LOGIN.DEMO_OWNER' | translate }}</li>
              <li><span class="mono">manager&#64;mise.az</span> — {{ 'LOGIN.DEMO_MANAGER' | translate }}</li>
              <li><span class="mono">cashier&#64;mise.az</span> — {{ 'LOGIN.DEMO_CASHIER' | translate }}</li>
              <li><span class="mono">other&#64;caspian.az</span> — {{ 'LOGIN.DEMO_OTHER' | translate }}</li>
            </ul>
          </div>
        } @else {
          <div class="hero-foot">Mise</div>
        }
      </section>

      <section class="form-panel">
        <div class="form-top">
          <div class="lang-switch" role="group" [attr.aria-label]="'LANG.LABEL' | translate">
            <svg lucideGlobe [size]="14"></svg>
            @for (code of langs; track code) {
              <button
                type="button"
                class="lang-btn"
                [class.active]="i18n.currentLang() === code"
                [attr.data-testid]="'login-lang-' + code"
                (click)="i18n.setLang(code)"
              >
                {{ 'LANG.' + code.toUpperCase() | translate }}
              </button>
            }
          </div>
        </div>

        <div class="form-card fade-in">
          <div class="mobile-brand">
            <svg viewBox="0 0 32 32" width="28" height="28" fill="none" aria-hidden="true">
              <rect x="2" y="2" width="28" height="28" rx="8" fill="#0E7C66" />
              <path d="M8 22V11L13.5 17.5L16 14.5L18.5 17.5L24 11V22" stroke="#F7F5F0" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" />
            </svg>
            <span class="logo-wordmark-dark">Mise</span>
          </div>

          <h2>{{ 'LOGIN.TITLE' | translate }}</h2>
          <p class="subtitle">{{ 'LOGIN.SUBTITLE' | translate }}</p>

          @if (errorKey()) {
            <div class="mise-alert mise-alert-danger" role="alert" data-testid="login-error">
              <div class="mise-alert-body">
                <svg lucideInfo [size]="16" style="flex-shrink:0;margin-top:1px"></svg>
                <span>{{ errorKey() | translate }}</span>
              </div>
            </div>
          }

          <form (ngSubmit)="submit()" class="login-form" novalidate>
            <div>
              <label class="mise-label" for="email">{{ 'LOGIN.EMAIL' | translate }}</label>
              <input
                id="email"
                name="email"
                type="email"
                class="mise-input"
                autocomplete="username"
                required
                data-testid="login-email"
                [attr.aria-invalid]="emailError() ? 'true' : null"
                [attr.aria-describedby]="emailError() ? 'login-email-err' : null"
                [placeholder]="'LOGIN.EMAIL_PLACEHOLDER' | translate"
                [(ngModel)]="email"
                (ngModelChange)="emailError.set(false)"
              />
              @if (emailError()) {
                <span id="login-email-err" class="mise-field-error">{{ 'COMMON.REQUIRED_FIELD' | translate }}</span>
              }
            </div>

            <div>
              <label class="mise-label" for="password">{{ 'LOGIN.PASSWORD' | translate }}</label>
              <div class="pw-wrap">
                <input
                  id="password"
                  name="password"
                  [type]="showPassword() ? 'text' : 'password'"
                  class="mise-input pw-input"
                  autocomplete="current-password"
                  required
                  data-testid="login-password"
                  [attr.aria-invalid]="passwordError() ? 'true' : null"
                  [attr.aria-describedby]="passwordError() ? 'login-pw-err' : null"
                  [placeholder]="'LOGIN.PASSWORD_PLACEHOLDER' | translate"
                  [(ngModel)]="password"
                  (ngModelChange)="passwordError.set(false)"
                />
                <button
                  type="button"
                  class="pw-toggle"
                  (click)="showPassword.set(!showPassword())"
                  [attr.aria-label]="'LOGIN.TOGGLE_PW' | translate"
                  data-testid="login-pw-toggle"
                >
                  {{ showPassword() ? '🙈' : '👁' }}
                </button>
              </div>
              @if (passwordError()) {
                <span id="login-pw-err" class="mise-field-error">{{ 'COMMON.REQUIRED_FIELD' | translate }}</span>
              }
            </div>

            <button
              type="submit"
              class="mise-btn mise-btn-primary submit-btn"
              data-testid="login-submit"
              [disabled]="loading()"
            >
              {{ (loading() ? 'LOGIN.LOADING' : 'LOGIN.SUBMIT') | translate }}
            </button>
            @if (hasPairedDevice) {
              <a routerLink="/terminal" class="mise-btn mise-btn-secondary submit-btn pin-jump" data-testid="login-pin-jump">
                🔢 {{ 'LOGIN.PIN_TERMINAL_LINK' | translate }}
              </a>
            }
          </form>
        </div>
      </section>
    </div>
  `,
  styles: `
    .login-page {
      display: grid;
      grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
      min-height: 100vh;
      min-height: 100dvh;
    }

    .hero-panel {
      background: #121923;
      color: #f4f6f8;
      padding: 40px 48px;
      display: flex;
      flex-direction: column;
      justify-content: space-between;
      gap: 32px;
    }

    .logo-row,
    .mobile-brand {
      display: flex;
      align-items: center;
      gap: 10px;
    }

    .mobile-brand {
      display: none;
      margin-bottom: 16px;
    }

    .logo-wordmark {
      font-size: 22px;
      font-weight: 700;
      letter-spacing: -0.02em;
      color: #ffffff;
    }

    .logo-wordmark-dark {
      font-size: 20px;
      font-weight: 700;
      letter-spacing: -0.02em;
      color: var(--text-primary);
    }

    .hero-copy h1 {
      font-size: clamp(28px, 3vw, 38px);
      line-height: 1.15;
      color: #ffffff;
      max-width: 18ch;
      margin-bottom: 12px;
    }

    .hero-copy p {
      color: #c2ccd8;
      font-size: 16px;
      line-height: 24px;
      max-width: 40ch;
      margin: 0;
    }

    .hero-foot {
      font-size: 12px;
      color: #8c9aab;
    }

    .demo-legend {
      background: rgba(255, 255, 255, 0.06);
      border: 1px solid rgba(255, 255, 255, 0.14);
      border-radius: 12px;
      padding: 16px;
    }

    .legend-title {
      font-size: 12px;
      text-transform: uppercase;
      letter-spacing: 0.06em;
      color: #82e5cd;
      font-weight: 600;
      margin-bottom: 6px;
    }

    .legend-note {
      margin: 0 0 10px;
      font-size: 13px;
      color: #e4ebf2;
    }

    .demo-legend ul {
      list-style: none;
      margin: 0;
      padding: 0;
      display: flex;
      flex-direction: column;
      gap: 4px;
      font-size: 12px;
      color: #cbd5e1;
    }

    .form-panel {
      background: var(--bg-canvas);
      display: flex;
      flex-direction: column;
      padding: 24px 32px;
    }

    .form-top {
      display: flex;
      justify-content: flex-end;
    }

    .lang-switch {
      display: inline-flex;
      align-items: center;
      gap: 4px;
      padding: 4px;
      border-radius: 8px;
      border: 1px solid var(--border-subtle);
      background: var(--bg-surface);
      color: var(--text-secondary);
    }

    .lang-btn {
      border: none;
      background: transparent;
      color: var(--text-secondary);
      font-size: 12px;
      font-weight: 600;
      min-height: 28px;
      padding: 4px 10px;
      border-radius: 6px;
      cursor: pointer;
    }

    .lang-btn.active {
      background: var(--bg-rail);
      color: #ffffff;
    }

    .form-card {
      margin: auto;
      width: 100%;
      max-width: 400px;
      background: var(--bg-surface);
      border: 1px solid var(--border-subtle);
      border-radius: var(--radius-md);
      padding: 32px;
    }

    .form-card h2 {
      font-size: 24px;
      line-height: 30px;
      margin-bottom: 8px;
    }

    .subtitle {
      color: var(--text-secondary);
      font-size: 14px;
      line-height: 20px;
      margin: 0 0 20px;
    }

    .login-form {
      display: flex;
      flex-direction: column;
      gap: 16px;
      margin-top: 12px;
    }

    .pw-wrap { position: relative; display: flex; align-items: center; }
    .pw-input { padding-right: 44px; width: 100%; }
    .pw-toggle { position: absolute; right: 6px; width: 32px; height: 32px; border: none; background: transparent; cursor: pointer; font-size: 16px; border-radius: 6px; display: grid; place-items: center; }
    .pin-jump { text-decoration: none; justify-content: center; }

    .submit-btn {
      width: 100%;
      min-height: 44px;
    }

    @media (max-width: 899px) {
      .login-page {
        grid-template-columns: 1fr;
      }

      .form-panel {
        order: -1;
        padding: 16px;
      }

      .form-card {
        margin: 12px auto 8px;
        padding: 24px 20px;
      }

      .mobile-brand {
        display: flex;
      }

      .hero-panel {
        display: none;
      }

      .hero-panel.has-demo {
        display: flex;
        padding: 20px 16px;
        gap: 12px;
      }

      .hero-panel.has-demo .hero-top,
      .hero-panel.has-demo .hero-copy {
        display: none;
      }

      .lang-btn {
        min-height: 36px;
        min-width: 40px;
      }
    }
  `,
})
export class LoginComponent {
  private readonly auth = inject(AuthService);
  private readonly router = inject(Router);
  readonly i18n = inject(I18nService);
  readonly langs: LangCode[] = ['az', 'ru', 'en'];
  readonly demoMode =
    environment.demoMode ||
    (typeof window !== 'undefined' &&
      (window as unknown as { __MISE_DEMO_MODE__?: boolean }).__MISE_DEMO_MODE__ === true);

  email = '';
  password = '';
  readonly loading = signal(false);
  readonly errorKey = signal('');
  readonly emailError = signal(false);
  readonly passwordError = signal(false);
  readonly showPassword = signal(false);
  readonly hasPairedDevice =
    typeof localStorage !== 'undefined' && Boolean(localStorage.getItem(DEVICE_TOKEN_KEY));

  submit(): void {
    this.errorKey.set('');
    const trimmedEmail = this.email.trim();
    this.emailError.set(!trimmedEmail);
    this.passwordError.set(!this.password);
    if (!trimmedEmail || !this.password) return;

    this.loading.set(true);
    this.auth.login(trimmedEmail, this.password).subscribe({
      next: () => {
        this.loading.set(false);
        void this.router.navigate(['/dashboard']);
      },
      error: (err: { status?: number }) => {
        this.loading.set(false);
        this.errorKey.set(err?.status === 0 ? 'LOGIN.NETWORK_ERROR' : 'LOGIN.ERROR');
      },
    });
  }
}
