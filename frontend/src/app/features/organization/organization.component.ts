import { Component, inject } from '@angular/core';
import { LucideBuilding, LucideMapPin, LucideShieldCheck, LucideWarehouse } from '@lucide/angular';
import { TranslatePipe } from '@ngx-translate/core';

import { I18nService } from '../../core/i18n.service';
import { TenantService } from '../../core/tenant.service';

@Component({
  selector: 'mise-organization',
  standalone: true,
  imports: [
    TranslatePipe,
    LucideBuilding,
    LucideMapPin,
    LucideWarehouse,
    LucideShieldCheck,
  ],
  template: `
    <div class="page fade-in">
      <div class="page-head">
        <div>
          <h1>{{ 'ORG.TITLE' | translate }}</h1>
          <p>{{ 'ORG.SUBTITLE' | translate }}</p>
        </div>
        @if (tenant.activeOrganization(); as org) {
          <span class="mise-badge mise-badge-teal">
            <svg lucideShieldCheck [size]="14"></svg>
            {{ org.name }} · {{ org.default_currency }}
          </span>
        }
      </div>

      <section class="mise-card">
        <h2>
          <svg lucideBuilding [size]="17"></svg>
          {{ 'ORG.COMPANIES' | translate }}
        </h2>
        <div class="mise-table-wrap">
          <table class="mise-table">
            <thead>
              <tr>
                <th>{{ 'SCOPE.COMPANY' | translate }}</th>
                <th>Code</th>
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
                  <td class="mono">{{ c.timezone }}</td>
                </tr>
              }
            </tbody>
          </table>
        </div>
      </section>

      <section class="mise-card">
        <h2>
          <svg lucideMapPin [size]="17"></svg>
          {{ 'ORG.BRANCHES' | translate }}
        </h2>
        <div class="branch-grid">
          @for (b of tenant.branches(); track b.id) {
            <div class="branch-card">
              <div class="b-top">
                <strong>{{ b.name }}</strong>
                <span class="mise-badge mise-badge-neutral mono">{{ b.code }}</span>
              </div>
              <div class="b-meta">{{ b.company_name }} · {{ b.address }}</div>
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
                    <span class="mono muted">{{ wh.code }}</span>
                  </div>
                }
              </div>
            </div>
          }
        </div>
      </section>

      <section class="mise-card">
        <h2>{{ 'ORG.MEMBERSHIPS' | translate }}</h2>
        <div class="mise-table-wrap">
          <table class="mise-table">
            <thead>
              <tr>
                <th>{{ 'SCOPE.ACTIVE_ORG' | translate }}</th>
                <th>Role</th>
                <th>Scope</th>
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
      </section>
    </div>
  `,
  styles: `
    .page {
      display: flex;
      flex-direction: column;
      gap: 18px;
    }

    .page-head {
      display: flex;
      align-items: flex-end;
      justify-content: space-between;
      gap: 16px;
      flex-wrap: wrap;
    }

    .page-head h1 {
      font-size: 26px;
      margin-bottom: 4px;
    }

    .page-head p {
      margin: 0;
      color: var(--text-secondary);
    }

    h2 {
      font-size: 16px;
      display: inline-flex;
      align-items: center;
      gap: 8px;
      margin-bottom: 14px;
    }

    .branch-grid {
      display: grid;
      grid-template-columns: repeat(auto-fit, minmax(260px, 1fr));
      gap: 12px;
    }

    .branch-card {
      border: 1px solid var(--border-subtle);
      border-radius: 10px;
      padding: 14px 16px;
      background: var(--bg-canvas);
      display: flex;
      flex-direction: column;
      gap: 8px;
    }

    .b-top {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 8px;
    }

    .b-meta {
      font-size: 12.5px;
      color: var(--text-secondary);
    }

    .b-tags {
      display: flex;
      gap: 6px;
      flex-wrap: wrap;
    }

    .wh-list {
      border-top: 1px solid var(--border-subtle);
      padding-top: 8px;
      display: flex;
      flex-direction: column;
      gap: 4px;
    }

    .wh-row {
      display: flex;
      align-items: center;
      gap: 6px;
      font-size: 12px;
      color: var(--text-secondary);
    }

    .muted {
      color: var(--text-muted);
      margin-left: auto;
    }
  `,
})
export class OrganizationComponent {
  readonly tenant = inject(TenantService);
  readonly i18n = inject(I18nService);
}
