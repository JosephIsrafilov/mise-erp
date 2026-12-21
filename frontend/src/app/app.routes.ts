import { Routes } from '@angular/router';

import { authGuard } from './core/auth.guard';
import { BusinessProfileComponent } from './features/business-profile/business-profile.component';
import { CatalogProductsComponent } from './features/catalog/catalog-products.component';
import { CatalogRefsComponent } from './features/catalog/catalog-refs.component';
import { DashboardComponent } from './features/dashboard/dashboard.component';
import { InventoryBalancesComponent } from './features/inventory/inventory-balances.component';
import { InventoryOpsComponent } from './features/inventory/inventory-ops.component';
import { LoginComponent } from './features/login/login.component';
import { OrganizationComponent } from './features/organization/organization.component';
import { PosReceiptsComponent } from './features/pos/pos-receipts.component';
import { PosRegisterComponent } from './features/pos/pos-register.component';
import { PosShiftsComponent } from './features/pos/pos-shifts.component';
import { PurchasingComponent } from './features/purchasing/purchasing.component';
import { UserSettingsComponent } from './features/user-settings/user-settings.component';
import { AppShellComponent } from './layout/app-shell.component';

export const routes: Routes = [
  { path: 'login', component: LoginComponent },
  {
    path: '',
    component: AppShellComponent,
    canActivate: [authGuard],
    children: [
      { path: '', pathMatch: 'full', redirectTo: 'dashboard' },
      { path: 'dashboard', component: DashboardComponent },
      // POS (Sprint 04 — Retail / Services / Hybrid)
      { path: 'pos', component: PosRegisterComponent },
      { path: 'pos/receipts', component: PosReceiptsComponent },
      { path: 'pos/shifts', component: PosShiftsComponent },
      // Catalog
      { path: 'catalog/products', component: CatalogProductsComponent },
      { path: 'catalog/categories', component: CatalogRefsComponent, data: { tab: 'categories' } },
      { path: 'catalog/attributes', component: CatalogRefsComponent, data: { tab: 'attributes' } },
      { path: 'catalog/brands', component: CatalogRefsComponent, data: { tab: 'brands' } },
      { path: 'catalog/uoms', component: CatalogRefsComponent, data: { tab: 'uoms' } },
      { path: 'catalog/price-lists', component: CatalogRefsComponent, data: { tab: 'price-lists' } },
      // Inventory
      { path: 'inventory/balances', component: InventoryBalancesComponent },
      { path: 'inventory/movements', component: InventoryOpsComponent, data: { tab: 'movements' } },
      { path: 'inventory/receipts', component: InventoryOpsComponent, data: { tab: 'receipts' } },
      { path: 'inventory/transfers', component: InventoryOpsComponent, data: { tab: 'transfers' } },
      { path: 'inventory/adjustments', component: InventoryOpsComponent, data: { tab: 'adjustments' } },
      { path: 'inventory/counts', component: InventoryOpsComponent, data: { tab: 'counts' } },
      // Purchasing
      { path: 'purchasing/suppliers', component: PurchasingComponent, data: { tab: 'suppliers' } },
      { path: 'purchasing/orders', component: PurchasingComponent, data: { tab: 'orders' } },
      { path: 'purchasing/history', component: PurchasingComponent, data: { tab: 'history' } },
      // Workspace (Sprint 02 preserved)
      { path: 'profile', component: BusinessProfileComponent },
      { path: 'organization', component: OrganizationComponent },
      { path: 'settings', component: UserSettingsComponent },
    ],
  },
  { path: '**', redirectTo: 'dashboard' },
];
