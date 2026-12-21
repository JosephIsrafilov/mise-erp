import { HttpClient } from '@angular/common/http';
import { Injectable, computed, inject, signal } from '@angular/core';
import { Observable, tap } from 'rxjs';

import {
  Branch,
  BusinessProfileSummary,
  Company,
  MembershipSummary,
  Organization,
  TenantContextResponse,
} from './models';
import { BranchSwitchGuard, canSwitchScope } from './variant-picker.logic';

const COMPANY_KEY = 'mise_company_id';
const BRANCH_KEY = 'mise_branch_id';

@Injectable({ providedIn: 'root' })
export class TenantService {
  private readonly http = inject(HttpClient);
  private readonly guards = new Set<BranchSwitchGuard>();
  /** Monotonic epoch incremented on reset() and every loadContext() call to drop stale responses. */
  private contextEpoch = 0;

  readonly loaded = signal(false);
  readonly organizations = signal<Organization[]>([]);
  readonly companies = signal<Company[]>([]);
  readonly branches = signal<Branch[]>([]);
  readonly memberships = signal<MembershipSummary[]>([]);

  readonly selectedCompanyId = signal<string>(localStorage.getItem(COMPANY_KEY) ?? '');
  readonly selectedBranchId = signal<string>(localStorage.getItem(BRANCH_KEY) ?? '');
  /** Monotonic counter bumped on every committed company/branch change to invalidate stale requests. */
  readonly scopeVersion = signal(0);

  readonly activeOrganization = computed<Organization | null>(
    () => this.organizations()[0] ?? null
  );

  readonly filteredBranches = computed<Branch[]>(() => {
    const companyId = this.selectedCompanyId();
    const all = this.branches();
    if (!companyId) return all;
    return all.filter((b) => b.company === companyId);
  });

  readonly activeCompany = computed<Company | null>(() => {
    const id = this.selectedCompanyId();
    return this.companies().find((c) => c.id === id) ?? this.companies()[0] ?? null;
  });

  readonly activeBranch = computed<Branch | null>(() => {
    const id = this.selectedBranchId();
    const inCompany = this.filteredBranches();
    return inCompany.find((b) => b.id === id) ?? inCompany[0] ?? null;
  });

  readonly activePermissions = computed<Set<string>>(() => {
    const branch = this.activeBranch();
    const perms = new Set<string>();
    for (const m of this.memberships()) {
      if (branch && m.organization_id !== branch.organization) continue;
      if (branch) {
        const companyOk = m.all_companies || m.company_ids.includes(branch.company);
        const branchOk = m.all_branches ? companyOk : m.branch_ids.includes(branch.id);
        if (!branchOk) continue;
      }
      for (const p of m.permissions) perms.add(p);
    }
    return perms;
  });

  readonly activeRoleCodes = computed<string[]>(() => {
    const branch = this.activeBranch();
    const roles = new Set<string>();
    for (const m of this.memberships()) {
      if (branch && m.organization_id !== branch.organization) continue;
      roles.add(m.role_code);
    }
    return Array.from(roles);
  });

  hasPermission(code: string): boolean {
    return this.activePermissions().has(code);
  }

  registerSwitchGuard(guard: BranchSwitchGuard): () => void {
    this.guards.add(guard);
    return () => this.guards.delete(guard);
  }

  loadContext(): Observable<TenantContextResponse> {
    const epoch = ++this.contextEpoch;
    return this.http.get<TenantContextResponse>('/api/v1/tenancy/context/').pipe(
      tap((ctx) => {
        if (epoch !== this.contextEpoch) return;
        this.organizations.set(ctx.organizations);
        this.companies.set(ctx.companies);
        this.branches.set(ctx.branches);
        this.memberships.set(ctx.memberships);

        const validCompany =
          ctx.companies.find((c) => c.id === this.selectedCompanyId()) ?? ctx.companies[0];
        if (validCompany) {
          this.selectedCompanyId.set(validCompany.id);
          localStorage.setItem(COMPANY_KEY, validCompany.id);
        } else {
          this.selectedCompanyId.set('');
          localStorage.removeItem(COMPANY_KEY);
        }

        const companyBranches = ctx.branches.filter(
          (b) => !validCompany || b.company === validCompany.id
        );
        const validBranch =
          companyBranches.find((b) => b.id === this.selectedBranchId()) ?? companyBranches[0];
        if (validBranch) {
          this.selectedBranchId.set(validBranch.id);
          localStorage.setItem(BRANCH_KEY, validBranch.id);
        } else {
          this.selectedBranchId.set('');
          localStorage.removeItem(BRANCH_KEY);
        }
        this.scopeVersion.update((v) => v + 1);
        this.loaded.set(true);
      })
    );
  }

  selectCompany(companyId: string): boolean {
    if (!canSwitchScope(this.selectedCompanyId(), companyId, this.guards)) {
      return false;
    }
    this.selectedCompanyId.set(companyId);
    localStorage.setItem(COMPANY_KEY, companyId);
    const firstBranch = this.branches().find((b) => b.company === companyId);
    if (firstBranch) {
      this.selectedBranchId.set(firstBranch.id);
      localStorage.setItem(BRANCH_KEY, firstBranch.id);
    }
    this.scopeVersion.update((v) => v + 1);
    return true;
  }

  selectBranch(branchId: string): boolean {
    if (!canSwitchScope(this.selectedBranchId(), branchId, this.guards)) {
      return false;
    }
    this.selectedBranchId.set(branchId);
    localStorage.setItem(BRANCH_KEY, branchId);
    const branch = this.branches().find((b) => b.id === branchId);
    if (branch && branch.company !== this.selectedCompanyId()) {
      this.selectedCompanyId.set(branch.company);
      localStorage.setItem(COMPANY_KEY, branch.company);
    }
    this.scopeVersion.update((v) => v + 1);
    return true;
  }

  patchBranchProfileLocal(branchId: string, summary: BusinessProfileSummary): void {
    this.branches.update((list) =>
      list.map((b) => (b.id === branchId ? { ...b, business_profile: summary } : b))
    );
  }

  reset(): void {
    this.contextEpoch += 1;
    this.guards.clear();
    this.loaded.set(false);
    this.organizations.set([]);
    this.companies.set([]);
    this.branches.set([]);
    this.memberships.set([]);
    this.selectedCompanyId.set('');
    this.selectedBranchId.set('');
    this.scopeVersion.update((v) => v + 1);
    localStorage.removeItem(COMPANY_KEY);
    localStorage.removeItem(BRANCH_KEY);
  }
}
