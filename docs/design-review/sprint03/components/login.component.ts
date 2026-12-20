import { Component, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { Router } from '@angular/router';
import { LucideGlobe, LucideInfo, LucideShieldCheck } from '@lucide/angular';
import { TranslatePipe } from '@ngx-translate/core';

import { AuthService } from '../../core/auth.service';
import { I18nService } from '../../core/i18n.service';
import { LangCode } from '../../core/models';

@Component({
  selector: 'mise-login',
  standalone: true,
  imports: [FormsModule, TranslatePipe, LucideShieldCheck, LucideGlobe, LucideInfo],
  template: `
    <div class="login-page">
      <section class="hero-panel">
        <div class="hero-top">
          <div class="logo-row">
            <svg viewBox="0 0 32 32" width="34" height="34" fill="none" aria-hidden="true">
              <rect x="2" y="2" width="28" height="28" rx="8" fill="#0E7C66" />
              <path d="M8 22V11L13.5 17.5L16 14.5L18.5 17.5L24 11V22" stroke="#F7F5F0" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" />
            </svg>
            <span class="logo-wordmark">Mise</span>
          </div>
          <span class="hero-pill">
            <svg lucideShieldCheck [size]="14"></svg>
            {{ 'BRAND.INDEPENDENT_BADGE' | translate }}
          </span>
        </div>

        <div class="hero-copy">
          <h1>{{ 'LOGIN.PITCH_TITLE' | translate }}</h1>
          <p>{{ 'LOGIN.PITCH_DESC' | translate }}</p>

          <div class="mode-strip">
            <span class="mode-tag">{{ 'MODES.retail' | translate }}</span>
            <span class="mode-tag">{{ 'MODES.restaurant' | translate }}</span>
            <span class="mode-tag">{{ 'MODES.services' | translate }}</span>
            <span class="mode-tag">{{ 'MODES.hybrid' | translate }}</span>
          </div>
        </div>

        <div class="demo-legend">
          <div class="legend-title">{{ 'LOGIN.DEMO_HINT_TITLE' | translate }}</div>
          <ul>
            <li><span class="mono">owner&#64;mise.az</span> — {{ 'LOGIN.DEMO_HINT_OWNER' | translate }}</li>
            <li><span class="mono">manager&#64;mise.az</span> — {{ 'LOGIN.DEMO_HINT_MANAGER' | translate }}</li>
            <li><span class="mono">cashier&#64;mise.az</span> — {{ 'LOGIN.DEMO_HINT_CASHIER' | translate }}</li>
            <li><span class="mono">other&#64;caspian.az</span> — {{ 'LOGIN.DEMO_HINT_OTHER' | translate }}</li>
          </ul>
          <div class="legend-note">{{ 'LOGIN.DEMO_HINT_PW' | translate }}</div>
        </div>
      </section>

      <section class="form-panel">
        <div class="form-top">
          <div class="lang-switch">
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
          <h2>{{ 'LOGIN.TITLE' | translate }}</h2>
          <p class="subtitle">{{ 'LOGIN.SUBTITLE' | translate }}</p>

          @if (errorKey()) {
            <div class="mise-alert mise-alert-danger" role="alert" data-testid="login-error">
              <svg lucideInfo [size]="16"></svg>
              <span>{{ errorKey() | translate }}</span>
            </div>
          }

          <form (ngSubmit)="submit()" class="login-form">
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
                [placeholder]="'LOGIN.EMAIL_PLACEHOLDER' | translate"
                [(ngModel)]="email"
              />
            </div>

            <div>
              <label class="mise-label" for="password">{{ 'LOGIN.PASSWORD' | translate }}</label>
              <input
                id="password"
                name="password"
                type="password"
                class="mise-input"
                autocomplete="current-password"
                required
                data-testid="login-password"
                [placeholder]="'LOGIN.PASSWORD_PLACEHOLDER' | translate"
                [(ngModel)]="password"
              />
            </div>

            <button
              type="submit"
              class="mise-btn mise-btn-primary submit-btn"
              data-testid="login-submit"
              [disabled]="loading()"
            >
              {{ (loading() ? 'LOGIN.LOADING' : 'LOGIN.SUBMIT') | translate }}
            </button>
          </form>
        </div>
      </section>
    </div>
  `,
  styles: `
    .login-page {
      display: grid;
      grid-template-columns: minmax(0, 1.08fr) minmax(0, 0.92fr);
      min-height: 100vh;
    }

    .hero-panel {
      background:
        radial-gradient(circle at 18% 12%, rgba(14, 124, 102, 0.28), transparent 48%),
        radial-gradient(circle at 86% 88%, rgba(200, 100, 40, 0.16), transparent 44%),
        #121923;
      color: #f4f6f8;
      padding: 40px 48px;
      display: flex;
      flex-direction: column;
      justify-content: space-between;
      gap: 32px;
    }

    .hero-top {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 16px;
      flex-wrap: wrap;
    }

    .logo-row {
      display: flex;
      align-items: center;
      gap: 12px;
    }

    .logo-wordmark {
      font-family: var(--font-display);
      font-size: 26px;
      font-weight: 700;
      letter-spacing: -0.03em;
    }

    .hero-pill {
      display: inline-flex;
      align-items: center;
      gap: 6px;
      padding: 6px 12px;
      border-radius: 999px;
      font-size: 12px;
      font-weight: 600;
      color: #82e5cd;
      background: rgba(14, 124, 102, 0.2);
      border: 1px solid rgba(130, 229, 205, 0.22);
    }

    .hero-copy h1 {
      font-size: clamp(30px, 3.2vw, 44px);
      line-height: 1.1;
      color: #ffffff;
      max-width: 18ch;
      margin-bottom: 16px;
    }

    .hero-copy p {
      color: #a9b5c4;
      font-size: 15.5px;
      max-width: 48ch;
      margin: 0 0 24px;
    }

    .mode-strip {
      display: flex;
      gap: 8px;
      flex-wrap: wrap;
    }

    .mode-tag {
      padding: 5px 12px;
      border-radius: 6px;
      background: rgba(255, 255, 255, 0.08);
      border: 1px solid rgba(255, 255, 255, 0.12);
      font-size: 12px;
      font-weight: 600;
      color: #e4ebf2;
    }

    .demo-legend {
      background: rgba(255, 255, 255, 0.04);
      border: 1px solid rgba(255, 255, 255, 0.09);
      border-radius: 12px;
      padding: 16px 18px;
    }

    .legend-title {
      font-size: 11px;
      text-transform: uppercase;
      letter-spacing: 0.08em;
      color: #82e5cd;
      font-weight: 700;
      margin-bottom: 8px;
    }

    .demo-legend ul {
      list-style: none;
      margin: 0;
      padding: 0;
      display: flex;
      flex-direction: column;
      gap: 5px;
      font-size: 12.5px;
      color: #cbd5e1;
    }

    .legend-note {
      margin-top: 10px;
      font-size: 11.5px;
      color: #8c9aab;
    }

    .form-panel {
      background: var(--bg-canvas);
      display: flex;
      flex-direction: column;
      padding: 28px 40px;
    }

    .form-top {
      display: flex;
      justify-content: flex-end;
    }

    .lang-switch {
      display: inline-flex;
      align-items: center;
      gap: 4px;
      padding: 4px 6px;
      border-radius: 8px;
      border: 1px solid var(--border-subtle);
      background: var(--bg-surface);
      color: var(--text-muted);
    }

    .lang-btn {
      border: none;
      background: transparent;
      color: var(--text-secondary);
      font-size: 11.5px;
      font-weight: 700;
      padding: 4px 9px;
      border-radius: 5px;
      cursor: pointer;
    }

    .lang-btn.active {
      background: var(--bg-rail);
      color: #fff;
    }

    .form-card {
      margin: auto;
      width: 100%;
      max-width: 410px;
      background: var(--bg-surface);
      border: 1px solid var(--border-subtle);
      border-radius: 16px;
      padding: 34px 32px;
      box-shadow: var(--shadow-card);
    }

    .form-card h2 {
      font-size: 24px;
      margin-bottom: 6px;
    }

    .subtitle {
      color: var(--text-secondary);
      font-size: 13.5px;
      margin: 0 0 22px;
    }

    .login-form {
      display: flex;
      flex-direction: column;
      gap: 16px;
      margin-top: 14px;
    }

    .submit-btn {
      width: 100%;
      padding: 11px 16px;
      font-size: 14px;
      margin-top: 4px;
    }

    @media (max-width: 900px) {
      .login-page {
        grid-template-columns: 1fr;
      }
      .hero-panel {
        padding: 28px 24px;
      }
    }
  `,
})
export class LoginComponent {
  private readonly auth = inject(AuthService);
  private readonly router = inject(Router);
  readonly i18n = inject(I18nService);
  readonly langs: LangCode[] = ['az', 'ru', 'en'];

  email = '';
  password = '';
  readonly loading = signal(false);
  readonly errorKey = signal('');

  submit(): void {
    this.errorKey.set('');
    this.loading.set(true);
    this.auth.login(this.email.trim(), this.password).subscribe({
      next: () => {
        this.loading.set(false);
        void this.router.navigate(['/dashboard']);
      },
      error: () => {
        this.loading.set(false);
        this.errorKey.set('LOGIN.ERROR');
      },
    });
  }
}
