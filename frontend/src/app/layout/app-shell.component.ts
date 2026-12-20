import { Component, OnInit, inject } from '@angular/core';
import { RouterLink, RouterLinkActive, RouterOutlet } from '@angular/router';
import {
  LucideBuilding,
  LucideGlobe,
  LucideLayoutDashboard,
  LucideLogOut,
  LucideSettings,
  LucideShieldCheck,
  LucideSlidersHorizontal,
  LucideUser,
} from '@lucide/angular';
import { TranslatePipe } from '@ngx-translate/core';

import { AuthService } from '../core/auth.service';
import { I18nService } from '../core/i18n.service';
import { LangCode } from '../core/models';
import { TenantService } from '../core/tenant.service';

@Component({
  selector: 'mise-app-shell',
  standalone: true,
  imports: [
    RouterOutlet,
    RouterLink,
    RouterLinkActive,
    TranslatePipe,
    LucideLayoutDashboard,
    LucideSlidersHorizontal,
    LucideBuilding,
    LucideSettings,
    LucideLogOut,
    LucideShieldCheck,
    LucideGlobe,
    LucideUser,
  ],
  template: `
    <div class="shell">
      <aside class="rail" aria-label="Primary navigation">
        <div class="brand">
          <div class="logo-mark" aria-hidden="true">
            <svg viewBox="0 0 32 32" width="28" height="28" fill="none">
              <rect x="2" y="2" width="28" height="28" rx="8" fill="#0E7C66" />
              <path d="M8 22V11L13.5 17.5L16 14.5L18.5 17.5L24 11V22" stroke="#F7F5F0" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" />
            </svg>
          </div>
          <div class="brand-text">
            <span class="brand-name">{{ 'BRAND.NAME' | translate }}</span>
            <span class="brand-sub">{{ 'BRAND.TAGLINE' | translate }}</span>
          </div>
        </div>

        <nav class="nav">
          <a routerLink="/dashboard" routerLinkActive="active" class="nav-item" data-testid="nav-dashboard">
            <svg lucideLayoutDashboard [size]="18"></svg>
            <span>{{ 'NAV.DASHBOARD' | translate }}</span>
          </a>
          <a routerLink="/profile" routerLinkActive="active" class="nav-item" data-testid="nav-profile">
            <svg lucideSlidersHorizontal [size]="18"></svg>
            <span>{{ 'NAV.PROFILE' | translate }}</span>
          </a>
          <a routerLink="/organization" routerLinkActive="active" class="nav-item" data-testid="nav-organization">
            <svg lucideBuilding [size]="18"></svg>
            <span>{{ 'NAV.ORGANIZATION' | translate }}</span>
          </a>
          <a routerLink="/settings" routerLinkActive="active" class="nav-item" data-testid="nav-settings">
            <svg lucideSettings [size]="18"></svg>
            <span>{{ 'NAV.SETTINGS' | translate }}</span>
          </a>
        </nav>

        <div class="rail-footer">
          <div class="independence-pill">
            <svg lucideShieldCheck [size]="14"></svg>
            <span>{{ 'BRAND.INDEPENDENT_BADGE' | translate }}</span>
          </div>

          <div class="user-card">
            <div class="avatar">
              <svg lucideUser [size]="16"></svg>
            </div>
            <div class="user-meta">
              <div class="user-name" data-testid="sidebar-user-name">{{ auth.currentUser()?.full_name }}</div>
              <div class="user-role">
                @for (role of tenant.activeRoleCodes(); track role) {
                  <span>{{ 'ROLES.' + role | translate }}</span>
                }
              </div>
            </div>
          </div>

          <button type="button" class="logout-btn" (click)="auth.logout()" data-testid="logout-btn">
            <svg lucideLogOut [size]="16"></svg>
            <span>{{ 'NAV.LOGOUT' | translate }}</span>
          </button>
        </div>
      </aside>

      <div class="workspace">
        <header class="topbar">
          <div class="scope-group">
            <div class="scope-field">
              <label for="company-sel">{{ 'SCOPE.COMPANY' | translate }}</label>
              <select
                id="company-sel"
                data-testid="company-selector"
                [value]="tenant.selectedCompanyId()"
                (change)="onCompanyChange($event)"
              >
                @for (company of tenant.companies(); track company.id) {
                  <option [value]="company.id">{{ company.name }}</option>
                }
              </select>
            </div>

            <div class="scope-divider" aria-hidden="true"></div>

            <div class="scope-field">
              <label for="branch-sel">{{ 'SCOPE.BRANCH' | translate }}</label>
              <select
                id="branch-sel"
                data-testid="branch-selector"
                [value]="tenant.selectedBranchId()"
                (change)="onBranchChange($event)"
              >
                @for (branch of tenant.filteredBranches(); track branch.id) {
                  <option [value]="branch.id">{{ branch.name }}</option>
                }
              </select>
            </div>

            @if (tenant.activeBranch()?.business_profile; as bp) {
              <a routerLink="/profile" class="mode-chip" [attr.data-mode]="bp.mode" data-testid="profile-badge">
                <span class="dot"></span>
                <span>{{ 'MODES.' + bp.mode | translate }}</span>
                <span class="chip-sep">·</span>
                <span class="chip-tmpl">{{ i18n.pick(bp.template_labels, bp.template_code) }}</span>
              </a>
            }
          </div>

          <div class="topbar-right">
            <div class="lang-switch" role="group" [attr.aria-label]="'LANG.LABEL' | translate">
              <svg lucideGlobe [size]="14" class="lang-icon"></svg>
              @for (code of langs; track code) {
                <button
                  type="button"
                  class="lang-btn"
                  [class.active]="i18n.currentLang() === code"
                  [attr.data-testid]="'lang-' + code"
                  (click)="i18n.setLang(code)"
                >
                  {{ 'LANG.' + code.toUpperCase() | translate }}
                </button>
              }
            </div>
          </div>
        </header>

        <main class="content">
          @if (tenant.loaded()) {
            <router-outlet />
          } @else {
            <div class="loading-state">{{ 'COMMON.LOADING' | translate }}</div>
          }
        </main>
      </div>
    </div>
  `,
  styles: `
    .shell {
      display: grid;
      grid-template-columns: 248px minmax(0, 1fr);
      min-height: 100vh;
      background: var(--bg-canvas);
    }

    .rail {
      background: var(--bg-rail);
      color: var(--text-on-rail);
      display: flex;
      flex-direction: column;
      padding: 20px 14px;
      border-right: 1px solid rgba(255, 255, 255, 0.06);
      position: sticky;
      top: 0;
      height: 100vh;
    }

    .brand {
      display: flex;
      align-items: center;
      gap: 11px;
      padding: 4px 8px 22px;
      border-bottom: 1px solid rgba(255, 255, 255, 0.08);
    }

    .brand-name {
      display: block;
      font-family: var(--font-display);
      font-size: 19px;
      font-weight: 700;
      letter-spacing: -0.03em;
      color: #fff;
      line-height: 1.1;
    }

    .brand-sub {
      display: block;
      font-size: 11px;
      color: var(--text-on-rail-muted);
      margin-top: 2px;
    }

    .nav {
      display: flex;
      flex-direction: column;
      gap: 4px;
      margin-top: 18px;
      flex: 1;
    }

    .nav-item {
      display: flex;
      align-items: center;
      gap: 11px;
      padding: 10px 12px;
      border-radius: 8px;
      color: #b4bfcd;
      font-size: 13.5px;
      font-weight: 500;
      transition: background var(--transition-fast), color var(--transition-fast);
    }

    .nav-item:hover {
      background: var(--bg-rail-elevated);
      color: #fff;
    }

    .nav-item.active {
      background: rgba(14, 124, 102, 0.22);
      color: #fff;
      box-shadow: inset 3px 0 0 #26b496;
    }

    .rail-footer {
      border-top: 1px solid rgba(255, 255, 255, 0.08);
      padding-top: 14px;
      display: flex;
      flex-direction: column;
      gap: 10px;
    }

    .independence-pill {
      display: flex;
      align-items: center;
      gap: 7px;
      padding: 6px 10px;
      border-radius: 6px;
      background: rgba(14, 124, 102, 0.16);
      color: #7ee2ca;
      font-size: 11px;
      font-weight: 600;
    }

    .user-card {
      display: flex;
      align-items: center;
      gap: 10px;
      padding: 8px;
      border-radius: 8px;
      background: var(--bg-rail-elevated);
    }

    .avatar {
      width: 32px;
      height: 32px;
      border-radius: 8px;
      background: rgba(255, 255, 255, 0.09);
      display: grid;
      place-items: center;
      color: #d6dde6;
      flex-shrink: 0;
    }

    .user-meta {
      min-width: 0;
    }

    .user-name {
      font-size: 12.5px;
      font-weight: 600;
      color: #fff;
      white-space: nowrap;
      overflow: hidden;
      text-overflow: ellipsis;
    }

    .user-role {
      font-size: 11px;
      color: #8c9aab;
      display: flex;
      gap: 6px;
      flex-wrap: wrap;
    }

    .logout-btn {
      display: flex;
      align-items: center;
      justify-content: center;
      gap: 8px;
      width: 100%;
      padding: 8px 12px;
      border-radius: 8px;
      background: transparent;
      border: 1px solid rgba(255, 255, 255, 0.14);
      color: #c7d0db;
      font-size: 12.5px;
      font-weight: 500;
      cursor: pointer;
      transition: background var(--transition-fast), color var(--transition-fast);
    }

    .logout-btn:hover {
      background: rgba(255, 255, 255, 0.08);
      color: #fff;
    }

    .workspace {
      display: flex;
      flex-direction: column;
      min-width: 0;
    }

    .topbar {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 16px;
      padding: 12px 28px;
      background: rgba(255, 255, 255, 0.92);
      backdrop-filter: blur(8px);
      border-bottom: 1px solid var(--border-subtle);
      position: sticky;
      top: 0;
      z-index: 20;
      flex-wrap: wrap;
    }

    .scope-group {
      display: flex;
      align-items: center;
      gap: 14px;
      flex-wrap: wrap;
    }

    .scope-field {
      display: flex;
      flex-direction: column;
      gap: 2px;
    }

    .scope-field label {
      font-size: 10px;
      text-transform: uppercase;
      letter-spacing: 0.07em;
      color: var(--text-muted);
      font-weight: 700;
    }

    .scope-field select {
      border: 1px solid var(--border-subtle);
      background: var(--bg-canvas);
      color: var(--text-primary);
      border-radius: 6px;
      padding: 5px 10px;
      font-weight: 600;
      font-size: 13px;
      min-width: 170px;
      cursor: pointer;
    }

    .scope-divider {
      width: 1px;
      height: 30px;
      background: var(--border-subtle);
    }

    .mode-chip {
      display: inline-flex;
      align-items: center;
      gap: 7px;
      padding: 6px 12px;
      border-radius: 999px;
      font-size: 12px;
      font-weight: 600;
      border: 1px solid var(--border-subtle);
      background: var(--accent-primary-soft);
      color: var(--accent-primary);
    }

    .mode-chip[data-mode='restaurant'] {
      background: var(--accent-warm-soft);
      color: var(--accent-warm);
      border-color: #f2cfb7;
    }

    .mode-chip[data-mode='services'] {
      background: var(--accent-info-soft);
      color: var(--accent-info);
      border-color: #c5dbf2;
    }

    .mode-chip[data-mode='hybrid'] {
      background: #eef2ec;
      color: #2f5d3a;
      border-color: #cbdac5;
    }

    .dot {
      width: 7px;
      height: 7px;
      border-radius: 50%;
      background: currentColor;
    }

    .chip-sep {
      opacity: 0.45;
    }

    .chip-tmpl {
      font-weight: 500;
      opacity: 0.9;
    }

    .lang-switch {
      display: inline-flex;
      align-items: center;
      gap: 3px;
      padding: 3px;
      border-radius: 8px;
      background: var(--bg-surface-muted);
      border: 1px solid var(--border-subtle);
    }

    .lang-icon {
      margin: 0 4px 0 6px;
      color: var(--text-muted);
    }

    .lang-btn {
      border: none;
      background: transparent;
      color: var(--text-secondary);
      padding: 4px 9px;
      border-radius: 5px;
      font-size: 11.5px;
      font-weight: 700;
      cursor: pointer;
    }

    .lang-btn.active {
      background: var(--bg-surface);
      color: var(--text-primary);
      box-shadow: 0 1px 2px rgba(0, 0, 0, 0.08);
    }

    .content {
      padding: 26px 28px 40px;
      max-width: 1320px;
      width: 100%;
    }

    .loading-state {
      padding: 60px 20px;
      text-align: center;
      color: var(--text-muted);
      font-weight: 500;
    }

    @media (max-width: 900px) {
      .shell {
        grid-template-columns: 1fr;
      }
      .rail {
        position: static;
        height: auto;
      }
    }
  `,
})
export class AppShellComponent implements OnInit {
  readonly auth = inject(AuthService);
  readonly tenant = inject(TenantService);
  readonly i18n = inject(I18nService);
  readonly langs: LangCode[] = ['az', 'ru', 'en'];

  ngOnInit(): void {
    this.auth.fetchMe().subscribe({ error: () => this.auth.logout() });
    this.tenant.loadContext().subscribe({ error: () => this.auth.logout() });
  }

  onCompanyChange(event: Event): void {
    const id = (event.target as HTMLSelectElement).value;
    this.tenant.selectCompany(id);
  }

  onBranchChange(event: Event): void {
    const id = (event.target as HTMLSelectElement).value;
    this.tenant.selectBranch(id);
  }
}
