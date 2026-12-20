import { Component, inject } from '@angular/core';
import { LucideBuilding, LucideMapPin, LucideWarehouse } from '@lucide/angular';
import { TranslatePipe } from '@ngx-translate/core';

import { I18nService } from '../../core/i18n.service';
import { TenantService } from '../../core/tenant.service';

@Component({
  selector: 'mise-organization',
  standalone: true,
  imports: [TranslatePipe, LucideBuilding, LucideMapPin, LucideWarehouse],
  template: `
    <div class="erp-page fade-in">
      <div class="erp-header">
        <div>
          <h1>{{ 'ORG.TITLE' | translate }}</h1>
          <p>{{ 'ORG.SUBTITLE' | translate }}</p>
        </div>
        @if (tenant.activeOrganization(); as org) {
          <span class="mise-badge mise-badge-teal">{{ org.name }} · {{ org.default_currency }}</span>
        }
      </div>

      <section class="erp-panel">
        <div class="panel-head">
          <h2><svg lucideBuilding [size]="16"></svg> {{ 'ORG.COMPANIES' | translate }}</h2>
        </div>
        <div class="desktop-only-table mise-table-wrap">
          <table class="erp-table">
            <thead>
              <tr>
                <th>{{ 'SCOPE.COMPANY' | translate }}</th>
                <th>{{ 'ORG.COL_CODE' | translate }}</th>
                <th>{{ 'ORG.CURRENCY' | translate }}</th>
                <th>{{ 'ORG.TIMEZONE' | translate }}</th>
              </tr>
            </thead>
            <tbody>
              @for (c of tenant.companies(); track c.id) {
                <tr>
                  <td><strong>{{ c.name }}</strong></td>
                  <td class="mono">{{ c.code }}</td>
                  <td class="mono">{{ c.currency }}</td>
                  <td class="text-muted">{{ c.timezone }}</td>
                </tr>
              }
            </tbody>
          </table>
        </div>
        <div class="mobile-card-list">
          @for (c of tenant.companies(); track c.id) {
            <div class="m-card">
              <div class="m-card-top">
                <div class="m-card-title">{{ c.name }}</div>
                <span class="mise-badge mise-badge-neutral mono">{{ c.code }}</span>
              </div>
              <div class="m-card-meta"><span>{{ c.currency }}</span><span>{{ c.timezone }}</span></div>
            </div>
          }
        </div>
      </section>

      <section class="mise-card">
        <h2 style="margin-bottom:14px;display:inline-flex;align-items:center;gap:8px;">
          <svg lucideMapPin [size]="16"></svg>
          {{ 'ORG.BRANCHES' | translate }}
        </h2>
        <div class="branch-grid">
          @for (b of tenant.branches(); track b.id) {
            <div class="branch-card">
              <div class="b-top">
                <strong>{{ b.name }}</strong>
                <span class="mise-badge mise-badge-neutral mono">{{ b.code }}</span>
              </div>
              <div class="b-meta">{{ b.company_name }}@if (b.address) { · {{ b.address }} }</div>
              @if (b.business_profile; as bp) {
                <div class="b-tags">
                  <span class="mise-badge mise-badge-teal">{{ 'MODES.' + bp.mode | translate }}</span>
                  <span class="mise-badge mise-badge-warm">{{ i18n.pick(bp.template_labels, bp.template_code) }}</span>
                </div>
              }
              <div class="wh-list">
                @for (wh of b.warehouses; track wh.id) {
                  <div class="wh-row">
                    <svg lucideWarehouse [size]="14"></svg>
                    <span>{{ wh.name }}</span>
                    <span class="mono wh-code">{{ wh.code }}</span>
                  </div>
                }
              </div>
            </div>
          }
        </div>
      </section>

      <section class="erp-panel">
        <div class="panel-head">
          <h2>{{ 'ORG.MEMBERSHIPS' | translate }}</h2>
        </div>
        <div class="desktop-only-table mise-table-wrap">
          <table class="erp-table">
            <thead>
              <tr>
                <th>{{ 'SCOPE.ACTIVE_ORG' | translate }}</th>
                <th>{{ 'ORG.COL_ROLE' | translate }}</th>
                <th>{{ 'ORG.COL_SCOPE' | translate }}</th>
              </tr>
            </thead>
            <tbody>
              @for (m of tenant.memberships(); track m.id) {
                <tr>
                  <td><strong>{{ m.organization_name }}</strong></td>
                  <td><span class="mise-badge mise-badge-info">{{ 'ROLES.' + m.role_code | translate }}</span></td>
                  <td>
                    @if (m.all_companies && m.all_branches) {
                      {{ 'ORG.ALL_COMPANIES' | translate }} / {{ 'ORG.ALL_BRANCHES' | translate }}
                    } @else if (m.all_branches) {
                      {{ 'ORG.ALL_BRANCHES' | translate }} ({{ m.company_ids.length }})
                    } @else {
                      {{ 'ORG.SCOPED' | translate }} ({{ m.branch_ids.length }})
                    }
                  </td>
                </tr>
              }
            </tbody>
          </table>
        </div>
        <div class="mobile-card-list">
          @for (m of tenant.memberships(); track m.id) {
            <div class="m-card">
              <div class="m-card-top">
                <div class="m-card-title">{{ m.organization_name }}</div>
                <span class="mise-badge mise-badge-info">{{ 'ROLES.' + m.role_code | translate }}</span>
              </div>
            </div>
          }
        </div>
      </section>
    </div>
  `,
  styles: `
    .panel-head {
      padding: 12px 16px;
      border-bottom: 1px solid var(--border-subtle);
      background: var(--bg-surface-subtle);
    }
    .panel-head h2 { display: inline-flex; align-items: center; gap: 8px; }
    .branch-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(260px, 1fr)); gap: 12px; }
    .branch-card { border: 1px solid var(--border-subtle); border-radius: var(--radius-sm); padding: 14px 16px; background: var(--bg-canvas); display: flex; flex-direction: column; gap: 8px; }
    .b-top { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
    .b-meta { font-size: 13px; color: var(--text-secondary); }
    .b-tags { display: flex; gap: 6px; flex-wrap: wrap; }
    .wh-list { border-top: 1px solid var(--border-subtle); padding-top: 8px; display: flex; flex-direction: column; gap: 4px; }
    .wh-row { display: flex; align-items: center; gap: 6px; font-size: 12px; color: var(--text-secondary); }
    .wh-code { margin-left: auto; }
  `,
})
export class OrganizationComponent {
  readonly tenant = inject(TenantService);
  readonly i18n = inject(I18nService);
}
