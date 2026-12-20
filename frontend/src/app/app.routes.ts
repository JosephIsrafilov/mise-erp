import { Routes } from '@angular/router';

import { authGuard } from './core/auth.guard';
import { BusinessProfileComponent } from './features/business-profile/business-profile.component';
import { DashboardComponent } from './features/dashboard/dashboard.component';
import { LoginComponent } from './features/login/login.component';
import { OrganizationComponent } from './features/organization/organization.component';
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
      { path: 'profile', component: BusinessProfileComponent },
      { path: 'organization', component: OrganizationComponent },
      { path: 'settings', component: UserSettingsComponent },
    ],
  },
  { path: '**', redirectTo: 'dashboard' },
];
