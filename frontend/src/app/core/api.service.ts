import { HttpClient, HttpParams } from '@angular/common/http';
import { Injectable, inject } from '@angular/core';
import { Observable } from 'rxjs';

import {
  AuditLogItem,
  BusinessMode,
  BusinessProfile,
  CategoryConfig,
  DashboardSummary,
  LocalizedText,
  TemplateRegistryResponse,
} from './models';

@Injectable({ providedIn: 'root' })
export class ApiService {
  private readonly http = inject(HttpClient);

  getDashboardSummary(branchId: string, period = 'today'): Observable<DashboardSummary> {
    const params = new HttpParams().set('branch_id', branchId).set('period', period);
    return this.http.get<DashboardSummary>('/api/v1/dashboard/summary/', { params });
  }

  getTemplates(): Observable<TemplateRegistryResponse> {
    return this.http.get<TemplateRegistryResponse>('/api/v1/profiles/templates/');
  }

  getBranchProfile(branchId: string): Observable<BusinessProfile> {
    return this.http.get<BusinessProfile>(`/api/v1/profiles/branches/${branchId}/`);
  }

  updateBranchProfile(
    branchId: string,
    payload: {
      mode?: BusinessMode;
      enabled_modes?: BusinessMode[];
      template_code?: string;
      feature_flags?: Record<string, boolean>;
      apply_template_defaults?: boolean;
    }
  ): Observable<BusinessProfile> {
    return this.http.patch<BusinessProfile>(`/api/v1/profiles/branches/${branchId}/`, payload);
  }

  getCategories(branchId: string): Observable<CategoryConfig[]> {
    const params = new HttpParams().set('branch_id', branchId);
    return this.http.get<CategoryConfig[]>('/api/v1/profiles/categories/', { params });
  }

  createCategory(payload: {
    branch: string;
    code: string;
    name_i18n: LocalizedText;
    applies_to_mode: BusinessMode;
    attribute_definitions?: Array<{ key: string; type: string }>;
  }): Observable<CategoryConfig> {
    return this.http.post<CategoryConfig>('/api/v1/profiles/categories/', payload);
  }

  deleteCategory(categoryId: string): Observable<void> {
    return this.http.delete<void>(`/api/v1/profiles/categories/${categoryId}/`);
  }

  getAuditLogs(branchId: string, limit = 12): Observable<AuditLogItem[]> {
    const params = new HttpParams().set('branch_id', branchId).set('limit', String(limit));
    return this.http.get<AuditLogItem[]>('/api/v1/audit/logs/', { params });
  }
}
