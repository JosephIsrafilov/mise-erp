import {
  Component,
  DestroyRef,
  ElementRef,
  HostListener,
  OnInit,
  ViewChild,
  inject,
  signal,
} from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { NavigationEnd, Router, RouterLink, RouterLinkActive, RouterOutlet } from '@angular/router';
import {
  LucideArrowLeftRight,
  LucideBuilding,
  LucideChevronDown,
  LucideClipboardCheck,
  LucideClipboardList,
  LucideGlobe,
  LucideHistory,
  LucideLayers,
  LucideLayoutDashboard,
  LucideLogOut,
  LucideMenu,
  LucidePackage,
  LucidePackageCheck,
  LucidePanelLeftClose,
  LucidePanelLeftOpen,
  LucideReceipt,
  LucideRuler,
  LucideSettings,
  LucideShoppingBag,
  LucideSlidersHorizontal,
  LucideSparkles,
  LucideTag,
  LucideTruck,
  LucideUser,
  LucideWarehouse,
  LucideWrench,
  LucideX,
} from '@lucide/angular';
import { TranslatePipe } from '@ngx-translate/core';
import { filter } from 'rxjs';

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
    LucideGlobe,
    LucideUser,
    LucidePackage,
    LucideTag,
    LucideSparkles,
    LucideLayers,
    LucideRuler,
    LucideWarehouse,
    LucideHistory,
    LucidePackageCheck,
    LucideArrowLeftRight,
    LucideWrench,
    LucideClipboardCheck,
    LucideTruck,
    LucideClipboardList,
    LucideMenu,
    LucideX,
    LucideChevronDown,
    LucidePanelLeftClose,
    LucidePanelLeftOpen,
    LucideShoppingBag,
    LucideReceipt,
  ],
  template: `
    <div
      class="shell"
      [class.rail-collapsed]="collapsed()"
      [class.mobile-open]="mobileMenuOpen()"
    >
      @if (mobileMenuOpen()) {
        <div
          class="rail-backdrop"
          data-testid="mobile-nav-backdrop"
          (click)="closeMobileMenu(true)"
        ></div>
      }

      <aside
        class="rail"
        [attr.aria-label]="'NAV.GROUP_OVERVIEW' | translate"
        data-testid="sidebar-rail"
      >
        <div class="brand-row">
          <div class="brand">
            <div class="logo-mark" aria-hidden="true">
              <svg viewBox="0 0 32 32" width="26" height="26" fill="none">
                <rect x="2" y="2" width="28" height="28" rx="8" fill="#0E7C66" />
                <path d="M8 22V11L13.5 17.5L16 14.5L18.5 17.5L24 11V22" stroke="#F7F5F0" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" />
              </svg>
            </div>
            <div class="brand-text">
              <span class="brand-name">{{ 'BRAND.NAME' | translate }}</span>
              <span class="brand-sub">{{ 'BRAND.TAGLINE' | translate }}</span>
            </div>
          </div>

          <button
            type="button"
            class="rail-icon-btn desktop-toggle"
            [attr.aria-label]="(collapsed() ? 'NAV.EXPAND' : 'NAV.COLLAPSE') | translate"
            [attr.title]="(collapsed() ? 'NAV.EXPAND' : 'NAV.COLLAPSE') | translate"
            data-testid="sidebar-collapse-btn"
            (click)="toggleCollapse()"
          >
            @if (collapsed()) {
              <svg lucidePanelLeftOpen [size]="16"></svg>
            } @else {
              <svg lucidePanelLeftClose [size]="16"></svg>
            }
          </button>

          <button
            type="button"
            class="rail-icon-btn mobile-close-btn"
            [attr.aria-label]="'NAV.MENU_CLOSE' | translate"
            data-testid="mobile-nav-close"
            (click)="closeMobileMenu(true)"
          >
            <svg lucideX [size]="18"></svg>
          </button>
        </div>

        <nav class="nav">
          <div class="nav-group">
            <a
              routerLink="/dashboard"
              routerLinkActive="active"
              class="nav-item"
              [attr.title]="'NAV.DASHBOARD' | translate"
              [attr.aria-label]="'NAV.DASHBOARD' | translate"
              data-testid="nav-dashboard"
            >
              <svg lucideLayoutDashboard [size]="18"></svg>
              <span class="nav-label">{{ 'NAV.DASHBOARD' | translate }}</span>
            </a>
          </div>

          @if (tenant.hasPermission('pos.sell') || tenant.hasPermission('kitchen.view')) {
            <div class="nav-group">
              <div class="nav-group-label">{{ 'NAV.GROUP_POS' | translate }}</div>
              @if (tenant.hasPermission('pos.sell')) {
                <a routerLink="/terminal" class="nav-item" [attr.title]="'NAV.TERMINAL' | translate" [attr.aria-label]="'NAV.TERMINAL' | translate" data-testid="nav-terminal">
                  <svg lucideSparkles [size]="18"></svg>
                  <span class="nav-label">{{ 'NAV.TERMINAL' | translate }}</span>
                </a>
                <a routerLink="/pos" [routerLinkActiveOptions]="{ exact: true }" routerLinkActive="active" class="nav-item" [attr.title]="'NAV.POS_REGISTER' | translate" [attr.aria-label]="'NAV.POS_REGISTER' | translate" data-testid="nav-pos-register">
                  <svg lucideShoppingBag [size]="18"></svg>
                  <span class="nav-label">{{ 'NAV.POS_REGISTER' | translate }}</span>
                </a>
                <a routerLink="/pos/receipts" routerLinkActive="active" class="nav-item" [attr.title]="'NAV.POS_RECEIPTS' | translate" [attr.aria-label]="'NAV.POS_RECEIPTS' | translate" data-testid="nav-pos-receipts">
                  <svg lucideReceipt [size]="18"></svg>
                  <span class="nav-label">{{ 'NAV.POS_RECEIPTS' | translate }}</span>
                </a>
                <a routerLink="/pos/shifts" routerLinkActive="active" class="nav-item" [attr.title]="'NAV.POS_SHIFTS' | translate" [attr.aria-label]="'NAV.POS_SHIFTS' | translate" data-testid="nav-pos-shifts">
                  <svg lucideHistory [size]="18"></svg>
                  <span class="nav-label">{{ 'NAV.POS_SHIFTS' | translate }}</span>
                </a>
              }
              @if (tenant.hasPermission('kitchen.view') || tenant.hasPermission('kitchen.manage')) {
                <a routerLink="/kds" class="nav-item" [attr.title]="'NAV.KDS' | translate" [attr.aria-label]="'NAV.KDS' | translate" data-testid="nav-kds">
                  <svg lucideClipboardList [size]="18"></svg>
                  <span class="nav-label">{{ 'NAV.KDS' | translate }}</span>
                </a>
              }
              @if (tenant.hasPermission('recipes.manage') || tenant.hasPermission('kitchen.manage')) {
                <a routerLink="/restaurant/skewers" routerLinkActive="active" class="nav-item" [attr.title]="'NAV.SKEWERS' | translate" [attr.aria-label]="'NAV.SKEWERS' | translate" data-testid="nav-skewers">
                  <svg lucideLayers [size]="18"></svg>
                  <span class="nav-label">{{ 'NAV.SKEWERS' | translate }}</span>
                </a>
              }
              @if (tenant.hasPermission('intelligence.view') || tenant.hasPermission('finance.view_reports')) {
                <a routerLink="/intelligence" routerLinkActive="active" class="nav-item" [attr.title]="'NAV.INTELLIGENCE' | translate" [attr.aria-label]="'NAV.INTELLIGENCE' | translate" data-testid="nav-intelligence">
                  <svg lucideSlidersHorizontal [size]="18"></svg>
                  <span class="nav-label">{{ 'NAV.INTELLIGENCE' | translate }}</span>
                </a>
              }
            </div>
          }

          @if (tenant.hasPermission('catalog.view')) {
            <div class="nav-group">
              <div class="nav-group-label">{{ 'NAV.GROUP_CATALOG' | translate }}</div>
              <a routerLink="/catalog/products" routerLinkActive="active" class="nav-item" [attr.title]="'NAV.CATALOG_PRODUCTS' | translate" [attr.aria-label]="'NAV.CATALOG_PRODUCTS' | translate" data-testid="nav-catalog-products">
                <svg lucidePackage [size]="18"></svg>
                <span class="nav-label">{{ 'NAV.CATALOG_PRODUCTS' | translate }}</span>
              </a>
              <a routerLink="/catalog/categories" routerLinkActive="active" class="nav-item" [attr.title]="'NAV.CATALOG_CATEGORIES' | translate" [attr.aria-label]="'NAV.CATALOG_CATEGORIES' | translate" data-testid="nav-catalog-categories">
                <svg lucideTag [size]="18"></svg>
                <span class="nav-label">{{ 'NAV.CATALOG_CATEGORIES' | translate }}</span>
              </a>
              <a routerLink="/catalog/attributes" routerLinkActive="active" class="nav-item" [attr.title]="'NAV.CATALOG_ATTRIBUTES' | translate" [attr.aria-label]="'NAV.CATALOG_ATTRIBUTES' | translate" data-testid="nav-catalog-attributes">
                <svg lucideSparkles [size]="18"></svg>
                <span class="nav-label">{{ 'NAV.CATALOG_ATTRIBUTES' | translate }}</span>
              </a>
              <a routerLink="/catalog/brands" routerLinkActive="active" class="nav-item" [attr.title]="'NAV.CATALOG_BRANDS' | translate" [attr.aria-label]="'NAV.CATALOG_BRANDS' | translate" data-testid="nav-catalog-brands">
                <svg lucideLayers [size]="18"></svg>
                <span class="nav-label">{{ 'NAV.CATALOG_BRANDS' | translate }}</span>
              </a>
              <a routerLink="/catalog/uoms" routerLinkActive="active" class="nav-item" [attr.title]="'NAV.CATALOG_UOMS' | translate" [attr.aria-label]="'NAV.CATALOG_UOMS' | translate" data-testid="nav-catalog-uoms">
                <svg lucideRuler [size]="18"></svg>
                <span class="nav-label">{{ 'NAV.CATALOG_UOMS' | translate }}</span>
              </a>
              <a routerLink="/catalog/price-lists" routerLinkActive="active" class="nav-item" [attr.title]="'NAV.CATALOG_PRICELISTS' | translate" [attr.aria-label]="'NAV.CATALOG_PRICELISTS' | translate" data-testid="nav-catalog-pricelists">
                <svg lucideTag [size]="18"></svg>
                <span class="nav-label">{{ 'NAV.CATALOG_PRICELISTS' | translate }}</span>
              </a>
            </div>
          }

          @if (tenant.hasPermission('inventory.view')) {
            <div class="nav-group">
              <div class="nav-group-label">{{ 'NAV.GROUP_INVENTORY' | translate }}</div>
              <a routerLink="/inventory/balances" routerLinkActive="active" class="nav-item" [attr.title]="'NAV.INV_BALANCES' | translate" [attr.aria-label]="'NAV.INV_BALANCES' | translate" data-testid="nav-inv-balances">
                <svg lucideWarehouse [size]="18"></svg>
                <span class="nav-label">{{ 'NAV.INV_BALANCES' | translate }}</span>
              </a>
              <a routerLink="/inventory/movements" routerLinkActive="active" class="nav-item" [attr.title]="'NAV.INV_MOVEMENTS' | translate" [attr.aria-label]="'NAV.INV_MOVEMENTS' | translate" data-testid="nav-inv-movements">
                <svg lucideHistory [size]="18"></svg>
                <span class="nav-label">{{ 'NAV.INV_MOVEMENTS' | translate }}</span>
              </a>
              @if (tenant.hasPermission('purchasing.view')) {
                <a routerLink="/inventory/receipts" routerLinkActive="active" class="nav-item" [attr.title]="'NAV.INV_RECEIPTS' | translate" [attr.aria-label]="'NAV.INV_RECEIPTS' | translate" data-testid="nav-inv-receipts">
                  <svg lucidePackageCheck [size]="18"></svg>
                  <span class="nav-label">{{ 'NAV.INV_RECEIPTS' | translate }}</span>
                </a>
              }
              <a routerLink="/inventory/transfers" routerLinkActive="active" class="nav-item" [attr.title]="'NAV.INV_TRANSFERS' | translate" [attr.aria-label]="'NAV.INV_TRANSFERS' | translate" data-testid="nav-inv-transfers">
                <svg lucideArrowLeftRight [size]="18"></svg>
                <span class="nav-label">{{ 'NAV.INV_TRANSFERS' | translate }}</span>
              </a>
              <a routerLink="/inventory/adjustments" routerLinkActive="active" class="nav-item" [attr.title]="'NAV.INV_ADJUSTMENTS' | translate" [attr.aria-label]="'NAV.INV_ADJUSTMENTS' | translate" data-testid="nav-inv-adjustments">
                <svg lucideWrench [size]="18"></svg>
                <span class="nav-label">{{ 'NAV.INV_ADJUSTMENTS' | translate }}</span>
              </a>
              <a routerLink="/inventory/counts" routerLinkActive="active" class="nav-item" [attr.title]="'NAV.INV_COUNTS' | translate" [attr.aria-label]="'NAV.INV_COUNTS' | translate" data-testid="nav-inv-counts">
                <svg lucideClipboardCheck [size]="18"></svg>
                <span class="nav-label">{{ 'NAV.INV_COUNTS' | translate }}</span>
              </a>
            </div>
          }

          @if (tenant.hasPermission('purchasing.view')) {
            <div class="nav-group">
              <div class="nav-group-label">{{ 'NAV.GROUP_PURCHASING' | translate }}</div>
              <a routerLink="/purchasing/suppliers" routerLinkActive="active" class="nav-item" [attr.title]="'NAV.PURCH_SUPPLIERS' | translate" [attr.aria-label]="'NAV.PURCH_SUPPLIERS' | translate" data-testid="nav-purch-suppliers">
                <svg lucideTruck [size]="18"></svg>
                <span class="nav-label">{{ 'NAV.PURCH_SUPPLIERS' | translate }}</span>
              </a>
              <a routerLink="/purchasing/orders" routerLinkActive="active" class="nav-item" [attr.title]="'NAV.PURCH_ORDERS' | translate" [attr.aria-label]="'NAV.PURCH_ORDERS' | translate" data-testid="nav-purch-orders">
                <svg lucideClipboardList [size]="18"></svg>
                <span class="nav-label">{{ 'NAV.PURCH_ORDERS' | translate }}</span>
              </a>
              @if (tenant.hasPermission('finance.view_cost')) {
                <a routerLink="/purchasing/history" routerLinkActive="active" class="nav-item" [attr.title]="'NAV.PURCH_HISTORY' | translate" [attr.aria-label]="'NAV.PURCH_HISTORY' | translate" data-testid="nav-purch-history">
                  <svg lucideHistory [size]="18"></svg>
                  <span class="nav-label">{{ 'NAV.PURCH_HISTORY' | translate }}</span>
                </a>
              }
            </div>
          }

          <div class="nav-group">
            <div class="nav-group-label">{{ 'NAV.GROUP_WORKSPACE' | translate }}</div>
            <a routerLink="/profile" routerLinkActive="active" class="nav-item" [attr.title]="'NAV.PROFILE' | translate" [attr.aria-label]="'NAV.PROFILE' | translate" data-testid="nav-profile">
              <svg lucideSlidersHorizontal [size]="18"></svg>
              <span class="nav-label">{{ 'NAV.PROFILE' | translate }}</span>
            </a>
            <a routerLink="/organization" routerLinkActive="active" class="nav-item" [attr.title]="'NAV.ORGANIZATION' | translate" [attr.aria-label]="'NAV.ORGANIZATION' | translate" data-testid="nav-organization">
              <svg lucideBuilding [size]="18"></svg>
              <span class="nav-label">{{ 'NAV.ORGANIZATION' | translate }}</span>
            </a>
            <a routerLink="/settings" routerLinkActive="active" class="nav-item" [attr.title]="'NAV.SETTINGS' | translate" [attr.aria-label]="'NAV.SETTINGS' | translate" data-testid="nav-settings">
              <svg lucideSettings [size]="18"></svg>
              <span class="nav-label">{{ 'NAV.SETTINGS' | translate }}</span>
            </a>
          </div>
        </nav>

        <div class="rail-footer">
          <div class="user-card">
            <div class="avatar" aria-hidden="true">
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

          <button
            type="button"
            class="logout-btn"
            [attr.title]="'NAV.LOGOUT' | translate"
            [attr.aria-label]="'NAV.LOGOUT' | translate"
            (click)="auth.logout()"
            data-testid="logout-btn"
          >
            <svg lucideLogOut [size]="16"></svg>
            <span class="nav-label">{{ 'NAV.LOGOUT' | translate }}</span>
          </button>
        </div>
      </aside>

      <div class="workspace">
        <header class="topbar">
          <!-- Desktop / Tablet >= 1024px -->
          <div class="scope-group desktop-topbar">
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

          <div class="topbar-right desktop-topbar">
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

          <!-- Compact Mobile/Small-Tablet < 1024px (56px bar) -->
          <div class="mobile-topbar">
            <button
              #menuToggleBtn
              type="button"
              class="tb-icon-btn"
              [attr.aria-label]="'NAV.MENU_OPEN' | translate"
              [attr.aria-expanded]="mobileMenuOpen()"
              data-testid="mobile-nav-toggle"
              (click)="openMobileMenu()"
            >
              <svg lucideMenu [size]="20"></svg>
            </button>

            <button
              type="button"
              class="mobile-branch-trigger"
              [attr.aria-label]="'NAV.BRANCH_PICKER' | translate"
              [attr.aria-expanded]="scopePopoverOpen()"
              data-testid="mobile-branch-trigger"
              (click)="toggleScopePopover()"
            >
              <span class="mb-title">{{ tenant.activeBranch()?.name || ('SCOPE.BRANCH' | translate) }}</span>
              <svg lucideChevronDown [size]="15"></svg>
            </button>

            <button
              type="button"
              class="tb-icon-btn"
              [attr.aria-label]="'NAV.PROFILE_MENU' | translate"
              [attr.aria-expanded]="profileMenuOpen()"
              data-testid="mobile-profile-trigger"
              (click)="toggleProfileMenu()"
            >
              <svg lucideUser [size]="18"></svg>
            </button>
          </div>
        </header>

        @if (scopePopoverOpen()) {
          <div class="popover-backdrop" (click)="scopePopoverOpen.set(false)"></div>
          <div class="mobile-popover scope-popover" role="dialog" [attr.aria-label]="'NAV.BRANCH_PICKER' | translate" data-testid="mobile-scope-popover">
            <div>
              <label class="mise-label" for="m-company-sel">{{ 'SCOPE.COMPANY' | translate }}</label>
              <select
                id="m-company-sel"
                class="mise-select"
                [value]="tenant.selectedCompanyId()"
                (change)="onCompanyChange($event)"
              >
                @for (company of tenant.companies(); track company.id) {
                  <option [value]="company.id">{{ company.name }}</option>
                }
              </select>
            </div>
            <div>
              <label class="mise-label" for="m-branch-sel">{{ 'SCOPE.BRANCH' | translate }}</label>
              <select
                id="m-branch-sel"
                class="mise-select"
                [value]="tenant.selectedBranchId()"
                (change)="onBranchChange($event); scopePopoverOpen.set(false)"
              >
                @for (branch of tenant.filteredBranches(); track branch.id) {
                  <option [value]="branch.id">{{ branch.name }}</option>
                }
              </select>
            </div>
          </div>
        }

        @if (profileMenuOpen()) {
          <div class="popover-backdrop" (click)="profileMenuOpen.set(false)"></div>
          <div class="mobile-popover profile-popover" role="dialog" [attr.aria-label]="'NAV.PROFILE_MENU' | translate" data-testid="mobile-profile-popover">
            <div class="pp-user">
              <strong>{{ auth.currentUser()?.full_name }}</strong>
              <span class="text-muted">{{ auth.currentUser()?.email }}</span>
            </div>
            <div class="pp-langs" role="group" [attr.aria-label]="'LANG.LABEL' | translate">
              @for (code of langs; track code) {
                <button
                  type="button"
                  class="mise-btn erp-btn-sm"
                  [class.mise-btn-primary]="i18n.currentLang() === code"
                  [class.mise-btn-secondary]="i18n.currentLang() !== code"
                  (click)="i18n.setLang(code)"
                >
                  {{ 'LANG.' + code.toUpperCase() | translate }}
                </button>
              }
            </div>
            <a routerLink="/settings" class="mise-btn mise-btn-secondary erp-btn-sm" (click)="profileMenuOpen.set(false)">
              <svg lucideSettings [size]="15"></svg>
              {{ 'NAV.SETTINGS' | translate }}
            </a>
            <button type="button" class="mise-btn mise-btn-ghost erp-btn-sm" (click)="auth.logout()">
              <svg lucideLogOut [size]="15"></svg>
              {{ 'NAV.LOGOUT' | translate }}
            </button>
          </div>
        }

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
      grid-template-columns: 236px minmax(0, 1fr);
      min-height: 100vh;
      min-height: 100dvh;
      background: var(--bg-canvas);
    }

    .shell.rail-collapsed {
      grid-template-columns: 64px minmax(0, 1fr);
    }

    .rail-backdrop,
    .popover-backdrop {
      display: none;
    }

    .rail {
      background: var(--bg-rail);
      color: var(--text-on-rail);
      display: flex;
      flex-direction: column;
      padding: 12px;
      border-right: 1px solid rgba(255, 255, 255, 0.08);
      position: sticky;
      top: 0;
      height: 100vh;
      height: 100dvh;
      overflow: hidden;
      z-index: 30;
    }

    .brand-row {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 8px;
      padding: 4px 4px 12px;
      border-bottom: 1px solid rgba(255, 255, 255, 0.08);
      flex-shrink: 0;
    }

    .brand {
      display: flex;
      align-items: center;
      gap: 10px;
      min-width: 0;
    }

    .brand-name {
      display: block;
      font-size: 16px;
      font-weight: 700;
      letter-spacing: -0.02em;
      color: #ffffff;
      line-height: 20px;
    }

    .brand-sub {
      display: block;
      font-size: 11px;
      line-height: 14px;
      color: var(--text-on-rail-muted);
      white-space: nowrap;
      overflow: hidden;
      text-overflow: ellipsis;
    }

    .rail-icon-btn {
      display: inline-flex;
      align-items: center;
      justify-content: center;
      min-width: 32px;
      min-height: 32px;
      border: 1px solid rgba(255, 255, 255, 0.12);
      border-radius: 6px;
      background: transparent;
      color: #cbd5e1;
      cursor: pointer;
      flex-shrink: 0;
    }

    .rail-icon-btn:hover {
      background: var(--bg-rail-elevated);
      color: #ffffff;
    }

    .mobile-close-btn {
      display: none;
    }

    .nav {
      display: flex;
      flex-direction: column;
      gap: 12px;
      margin-top: 12px;
      flex: 1;
      min-height: 0;
      overflow-y: auto;
      padding-right: 2px;
    }

    .nav-group {
      display: flex;
      flex-direction: column;
      gap: 2px;
    }

    .nav-group-label {
      font-size: 11px;
      font-weight: 600;
      text-transform: uppercase;
      letter-spacing: 0.06em;
      color: #8c9aab;
      padding: 4px 10px;
    }

    .nav-item {
      display: flex;
      align-items: center;
      gap: 10px;
      min-height: 36px;
      padding: 6px 10px;
      border-radius: var(--radius-sm);
      color: #c5ced9;
      font-size: 13px;
      font-weight: 500;
      text-decoration: none;
      transition: background var(--transition-fast), color var(--transition-fast);
    }

    .nav-item svg {
      flex-shrink: 0;
    }

    .nav-item:hover {
      background: var(--bg-rail-elevated);
      color: #ffffff;
      text-decoration: none;
    }

    .nav-item.active {
      background: rgba(14, 124, 102, 0.28);
      color: #ffffff;
      box-shadow: inset 3px 0 0 #2cc6a6;
    }

    .rail-footer {
      border-top: 1px solid rgba(255, 255, 255, 0.08);
      padding-top: 10px;
      margin-top: 8px;
      display: flex;
      flex-direction: column;
      gap: 8px;
      flex-shrink: 0;
    }

    .user-card {
      display: flex;
      align-items: center;
      gap: 10px;
      padding: 6px 8px;
      border-radius: var(--radius-sm);
      background: var(--bg-rail-elevated);
    }

    .avatar {
      width: 28px;
      height: 28px;
      border-radius: 6px;
      background: rgba(255, 255, 255, 0.1);
      display: grid;
      place-items: center;
      color: #e2e8f0;
      flex-shrink: 0;
    }

    .user-meta {
      min-width: 0;
    }

    .user-name {
      font-size: 12px;
      font-weight: 600;
      color: #ffffff;
      white-space: nowrap;
      overflow: hidden;
      text-overflow: ellipsis;
    }

    .user-role {
      font-size: 11px;
      color: #9aa7b7;
      display: flex;
      gap: 4px;
      flex-wrap: wrap;
    }

    .logout-btn {
      display: flex;
      align-items: center;
      justify-content: center;
      gap: 8px;
      width: 100%;
      min-height: 36px;
      padding: 6px 10px;
      border-radius: var(--radius-sm);
      background: transparent;
      border: 1px solid rgba(255, 255, 255, 0.18);
      color: #e2e8f0;
      font-size: 13px;
      font-weight: 500;
      cursor: pointer;
    }

    .logout-btn:hover {
      background: rgba(255, 255, 255, 0.1);
      color: #ffffff;
    }

    /* Collapsed 64px rail styles */
    .shell.rail-collapsed .brand-text,
    .shell.rail-collapsed .nav-label,
    .shell.rail-collapsed .nav-group-label,
    .shell.rail-collapsed .user-meta {
      display: none;
    }

    .shell.rail-collapsed .brand-row {
      flex-direction: column;
      padding-bottom: 10px;
    }

    .shell.rail-collapsed .nav-item,
    .shell.rail-collapsed .user-card,
    .shell.rail-collapsed .logout-btn {
      justify-content: center;
      padding-left: 0;
      padding-right: 0;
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
      min-height: 56px;
      padding: 8px 24px;
      background: var(--bg-surface);
      border-bottom: 1px solid var(--border-subtle);
      position: sticky;
      top: 0;
      z-index: 20;
    }

    .mobile-topbar {
      display: none;
    }

    .scope-group {
      display: flex;
      align-items: center;
      gap: 12px;
      flex-wrap: wrap;
      min-width: 0;
    }

    .scope-field {
      display: flex;
      flex-direction: column;
      gap: 2px;
    }

    .scope-field label {
      font-size: 10px;
      line-height: 12px;
      text-transform: uppercase;
      letter-spacing: 0.06em;
      color: var(--text-secondary);
      font-weight: 600;
    }

    .scope-field select {
      border: 1px solid var(--border-strong);
      background: var(--bg-canvas);
      color: var(--text-primary);
      border-radius: 8px;
      padding: 4px 10px;
      min-height: 32px;
      font-weight: 600;
      font-size: 13px;
      min-width: 150px;
      cursor: pointer;
    }

    .scope-divider {
      width: 1px;
      height: 28px;
      background: var(--border-subtle);
    }

    .mode-chip {
      display: inline-flex;
      align-items: center;
      gap: 6px;
      padding: 4px 10px;
      border-radius: 6px;
      font-size: 12px;
      font-weight: 600;
      border: 1px solid var(--border-subtle);
      background: var(--accent-primary-soft);
      color: #095848;
      white-space: nowrap;
    }

    .mode-chip[data-mode='restaurant'] {
      background: var(--accent-warm-soft);
      color: var(--accent-warm);
      border-color: var(--accent-warm-border);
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
      width: 6px;
      height: 6px;
      border-radius: 50%;
      background: currentColor;
    }

    .chip-sep { opacity: 0.5; }
    .chip-tmpl { font-weight: 500; }

    .lang-switch {
      display: inline-flex;
      align-items: center;
      gap: 2px;
      padding: 3px;
      border-radius: 8px;
      background: var(--bg-surface-muted);
      border: 1px solid var(--border-subtle);
    }

    .lang-icon {
      margin: 0 4px;
      color: var(--text-secondary);
    }

    .lang-btn {
      border: none;
      background: transparent;
      color: var(--text-secondary);
      padding: 4px 8px;
      border-radius: 6px;
      font-size: 12px;
      font-weight: 600;
      cursor: pointer;
    }

    .lang-btn.active {
      background: var(--bg-surface);
      color: var(--text-primary);
    }

    .content {
      padding: 24px;
      max-width: 1440px;
      width: 100%;
      min-width: 0;
    }

    .loading-state {
      padding: 48px 16px;
      text-align: center;
      color: var(--text-secondary);
    }

    /* < 1024px: overlay drawer navigation + 56px mobile header */
    @media (max-width: 1023px) {
      .shell,
      .shell.rail-collapsed {
        grid-template-columns: 1fr;
      }

      .desktop-topbar,
      .desktop-toggle {
        display: none;
      }

      .mobile-close-btn {
        display: inline-flex;
        min-width: 44px;
        min-height: 44px;
      }

      .rail {
        position: fixed;
        top: 0;
        left: 0;
        bottom: 0;
        width: min(296px, 86vw);
        height: 100dvh;
        transform: translateX(-105%);
        transition: transform 200ms cubic-bezier(0.2, 0.8, 0.2, 1);
        z-index: 50;
        box-shadow: var(--shadow-overlay);
      }

      .shell.mobile-open .rail {
        transform: translateX(0);
      }

      .shell.mobile-open .brand-text,
      .shell.mobile-open .nav-label,
      .shell.mobile-open .nav-group-label,
      .shell.mobile-open .user-meta {
        display: block;
      }

      .shell.mobile-open .nav-item,
      .shell.mobile-open .logout-btn {
        justify-content: flex-start;
        padding-left: 12px;
        padding-right: 12px;
        min-height: 44px;
      }

      .shell.mobile-open .brand-row {
        flex-direction: row;
      }

      .rail-backdrop {
        display: block;
        position: fixed;
        inset: 0;
        background: rgba(18, 25, 35, 0.45);
        z-index: 45;
      }

      .topbar {
        height: 56px;
        min-height: 56px;
        padding: 6px 12px;
      }

      .mobile-topbar {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 8px;
        width: 100%;
      }

      .tb-icon-btn {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        width: 44px;
        height: 44px;
        border: 1px solid var(--border-subtle);
        border-radius: 8px;
        background: var(--bg-surface);
        color: var(--text-primary);
        cursor: pointer;
        flex-shrink: 0;
      }

      .mobile-branch-trigger {
        flex: 1;
        min-width: 0;
        height: 44px;
        display: inline-flex;
        align-items: center;
        justify-content: space-between;
        gap: 6px;
        padding: 0 12px;
        border: 1px solid var(--border-subtle);
        border-radius: 8px;
        background: var(--bg-canvas);
        color: var(--text-primary);
        font-size: 14px;
        font-weight: 600;
        cursor: pointer;
      }

      .mb-title {
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
      }

      .popover-backdrop {
        display: block;
        position: fixed;
        inset: 0;
        z-index: 35;
        background: rgba(18, 25, 35, 0.25);
      }

      .mobile-popover {
        position: fixed;
        top: 62px;
        left: 12px;
        right: 12px;
        z-index: 40;
        background: var(--bg-surface);
        border: 1px solid var(--border-subtle);
        border-radius: var(--radius-md);
        box-shadow: var(--shadow-overlay);
        padding: 16px;
        display: flex;
        flex-direction: column;
        gap: 12px;
      }

      .pp-user {
        display: flex;
        flex-direction: column;
        gap: 2px;
        padding-bottom: 8px;
        border-bottom: 1px solid var(--border-subtle);
      }

      .pp-langs {
        display: grid;
        grid-template-columns: repeat(3, minmax(0, 1fr));
        gap: 8px;
      }

      .content {
        padding: 16px;
      }
    }

    @media (min-width: 1024px) and (max-width: 1279px) {
      .topbar {
        padding: 8px 16px;
      }
      .scope-field select {
        min-width: 136px;
      }
      .content {
        padding: 20px;
      }
    }
  `,
})
export class AppShellComponent implements OnInit {
  readonly auth = inject(AuthService);
  readonly tenant = inject(TenantService);
  readonly i18n = inject(I18nService);
  private readonly router = inject(Router);
  private readonly destroyRef = inject(DestroyRef);
  readonly langs: LangCode[] = ['az', 'ru', 'en'];

  readonly collapsed = signal(this.initialCollapsed());
  readonly mobileMenuOpen = signal(false);
  readonly scopePopoverOpen = signal(false);
  readonly profileMenuOpen = signal(false);

  @ViewChild('menuToggleBtn') private menuToggleBtn?: ElementRef<HTMLButtonElement>;

  private initialCollapsed(): boolean {
    if (typeof window === 'undefined') return false;
    return window.innerWidth >= 1024 && window.innerWidth < 1280;
  }

  ngOnInit(): void {
    const sessionVer = this.auth.sessionVersion();
    this.auth
      .fetchMe()
      .pipe(takeUntilDestroyed(this.destroyRef))
      .subscribe({
        error: () => {
          if (this.auth.sessionVersion() === sessionVer) this.auth.logout();
        },
      });
    this.tenant
      .loadContext()
      .pipe(takeUntilDestroyed(this.destroyRef))
      .subscribe({
        error: () => {
          if (this.auth.sessionVersion() === sessionVer) this.auth.logout();
        },
      });
    this.router.events
      .pipe(
        filter((e): e is NavigationEnd => e instanceof NavigationEnd),
        takeUntilDestroyed(this.destroyRef)
      )
      .subscribe(() => {
        if (this.mobileMenuOpen()) this.closeMobileMenu(false);
        this.scopePopoverOpen.set(false);
        this.profileMenuOpen.set(false);
      });
  }

  @HostListener('window:resize')
  onResize(): void {
    if (window.innerWidth >= 1024 && this.mobileMenuOpen()) {
      this.mobileMenuOpen.set(false);
    }
  }

  @HostListener('document:keydown.escape')
  onEscape(): void {
    if (this.mobileMenuOpen()) {
      this.closeMobileMenu(true);
    } else if (this.scopePopoverOpen()) {
      this.scopePopoverOpen.set(false);
    } else if (this.profileMenuOpen()) {
      this.profileMenuOpen.set(false);
    }
  }

  toggleCollapse(): void {
    this.collapsed.update((v) => !v);
  }

  openMobileMenu(): void {
    this.scopePopoverOpen.set(false);
    this.profileMenuOpen.set(false);
    this.mobileMenuOpen.set(true);
  }

  closeMobileMenu(restoreFocus: boolean): void {
    this.mobileMenuOpen.set(false);
    if (restoreFocus) {
      queueMicrotask(() => this.menuToggleBtn?.nativeElement.focus());
    }
  }

  toggleScopePopover(): void {
    this.profileMenuOpen.set(false);
    this.scopePopoverOpen.update((v) => !v);
  }

  toggleProfileMenu(): void {
    this.scopePopoverOpen.set(false);
    this.profileMenuOpen.update((v) => !v);
  }

  onCompanyChange(event: Event): void {
    const sel = event.target as HTMLSelectElement;
    const prev = this.tenant.selectedCompanyId();
    if (!this.tenant.selectCompany(sel.value)) {
      sel.value = prev;
    }
  }

  onBranchChange(event: Event): void {
    const sel = event.target as HTMLSelectElement;
    const prev = this.tenant.selectedBranchId();
    if (!this.tenant.selectBranch(sel.value)) {
      sel.value = prev;
    }
  }
}
