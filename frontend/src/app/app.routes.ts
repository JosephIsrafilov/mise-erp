import { Routes } from '@angular/router';

import { authGuard } from './core/auth.guard';
import { terminalOrAuthGuard } from './core/terminal.guard';
import { AppShellComponent } from './layout/app-shell.component';

export const routes: Routes = [
  {
    path: 'login',
    loadComponent: () => import('./features/login/login.component').then((m) => m.LoginComponent),
  },
  // Fullscreen PWA Front-of-House surfaces (NO ERP sidebar or admin header)
  {
    path: 'terminal',
    canActivate: [terminalOrAuthGuard],
    loadComponent: () =>
      import('./features/terminal/terminal-shell.component').then((m) => m.TerminalShellComponent),
  },
  {
    path: 'kds',
    canActivate: [terminalOrAuthGuard],
    loadComponent: () =>
      import('./features/kds/kds-screen.component').then((m) => m.KdsScreenComponent),
  },
  {
    path: '',
    component: AppShellComponent,
    canActivate: [authGuard],
    children: [
      { path: '', pathMatch: 'full', redirectTo: 'dashboard' },
      {
        path: 'dashboard',
        loadComponent: () =>
          import('./features/dashboard/dashboard.component').then((m) => m.DashboardComponent),
      },
      // Restaurant Back-Office & Intelligence (Sprint 05)
      {
        path: 'restaurant/skewers',
        loadComponent: () =>
          import('./features/restaurant/skewer-recipes.component').then(
            (m) => m.SkewerRecipesComponent
          ),
      },
      {
        path: 'intelligence',
        loadComponent: () =>
          import('./features/intelligence/intelligence.component').then(
            (m) => m.IntelligenceComponent
          ),
      },
      // POS (Sprint 04 — Retail / Services / Hybrid)
      {
        path: 'pos',
        loadComponent: () =>
          import('./features/pos/pos-register.component').then((m) => m.PosRegisterComponent),
      },
      {
        path: 'pos/receipts',
        loadComponent: () =>
          import('./features/pos/pos-receipts.component').then((m) => m.PosReceiptsComponent),
      },
      {
        path: 'pos/shifts',
        loadComponent: () =>
          import('./features/pos/pos-shifts.component').then((m) => m.PosShiftsComponent),
      },
      // Catalog
      {
        path: 'catalog/products',
        loadComponent: () =>
          import('./features/catalog/catalog-products.component').then(
            (m) => m.CatalogProductsComponent
          ),
      },
      {
        path: 'catalog/categories',
        loadComponent: () =>
          import('./features/catalog/catalog-refs.component').then((m) => m.CatalogRefsComponent),
        data: { tab: 'categories' },
      },
      {
        path: 'catalog/attributes',
        loadComponent: () =>
          import('./features/catalog/catalog-refs.component').then((m) => m.CatalogRefsComponent),
        data: { tab: 'attributes' },
      },
      {
        path: 'catalog/brands',
        loadComponent: () =>
          import('./features/catalog/catalog-refs.component').then((m) => m.CatalogRefsComponent),
        data: { tab: 'brands' },
      },
      {
        path: 'catalog/uoms',
        loadComponent: () =>
          import('./features/catalog/catalog-refs.component').then((m) => m.CatalogRefsComponent),
        data: { tab: 'uoms' },
      },
      {
        path: 'catalog/price-lists',
        loadComponent: () =>
          import('./features/catalog/catalog-refs.component').then((m) => m.CatalogRefsComponent),
        data: { tab: 'price-lists' },
      },
      // Inventory
      {
        path: 'inventory/balances',
        loadComponent: () =>
          import('./features/inventory/inventory-balances.component').then(
            (m) => m.InventoryBalancesComponent
          ),
      },
      {
        path: 'inventory/movements',
        loadComponent: () =>
          import('./features/inventory/inventory-ops.component').then(
            (m) => m.InventoryOpsComponent
          ),
        data: { tab: 'movements' },
      },
      {
        path: 'inventory/receipts',
        loadComponent: () =>
          import('./features/inventory/inventory-ops.component').then(
            (m) => m.InventoryOpsComponent
          ),
        data: { tab: 'receipts' },
      },
      {
        path: 'inventory/transfers',
        loadComponent: () =>
          import('./features/inventory/inventory-ops.component').then(
            (m) => m.InventoryOpsComponent
          ),
        data: { tab: 'transfers' },
      },
      {
        path: 'inventory/adjustments',
        loadComponent: () =>
          import('./features/inventory/inventory-ops.component').then(
            (m) => m.InventoryOpsComponent
          ),
        data: { tab: 'adjustments' },
      },
      {
        path: 'inventory/counts',
        loadComponent: () =>
          import('./features/inventory/inventory-ops.component').then(
            (m) => m.InventoryOpsComponent
          ),
        data: { tab: 'counts' },
      },
      // Purchasing
      {
        path: 'purchasing/suppliers',
        loadComponent: () =>
          import('./features/purchasing/purchasing.component').then((m) => m.PurchasingComponent),
        data: { tab: 'suppliers' },
      },
      {
        path: 'purchasing/orders',
        loadComponent: () =>
          import('./features/purchasing/purchasing.component').then((m) => m.PurchasingComponent),
        data: { tab: 'orders' },
      },
      {
        path: 'purchasing/history',
        loadComponent: () =>
          import('./features/purchasing/purchasing.component').then((m) => m.PurchasingComponent),
        data: { tab: 'history' },
      },
      // Workspace
      {
        path: 'profile',
        loadComponent: () =>
          import('./features/business-profile/business-profile.component').then(
            (m) => m.BusinessProfileComponent
          ),
      },
      {
        path: 'organization',
        loadComponent: () =>
          import('./features/organization/organization.component').then(
            (m) => m.OrganizationComponent
          ),
      },
      {
        path: 'settings',
        loadComponent: () =>
          import('./features/user-settings/user-settings.component').then(
            (m) => m.UserSettingsComponent
          ),
      },
    ],
  },
  { path: '**', redirectTo: 'dashboard' },
];
