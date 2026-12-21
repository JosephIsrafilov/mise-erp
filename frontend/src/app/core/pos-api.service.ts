import { HttpClient, HttpParams } from '@angular/common/http';
import { Injectable, inject } from '@angular/core';
import { Observable } from 'rxjs';

import { PaginatedResponse } from './erp.models';
import {
  PosCatalogItem,
  PosRegister,
  PosRefund,
  PosSale,
  PosShift,
} from './pos.models';

@Injectable({ providedIn: 'root' })
export class PosApiService {
  private readonly http = inject(HttpClient);

  private params(obj: Record<string, string | number | boolean | null | undefined>): HttpParams {
    let p = new HttpParams();
    for (const [k, v] of Object.entries(obj)) {
      if (v !== null && v !== undefined && v !== '') p = p.set(k, String(v));
    }
    return p;
  }

  getRegisters(branchId?: string): Observable<PosRegister[]> {
    return this.http.get<PosRegister[]>('/api/v1/pos/registers/', {
      params: this.params({ branch_id: branchId }),
    });
  }

  getCatalog(filters: {
    register_id?: string;
    branch_id?: string;
    search?: string;
    page?: number;
    page_size?: number;
  }): Observable<PaginatedResponse<PosCatalogItem>> {
    return this.http.get<PaginatedResponse<PosCatalogItem>>('/api/v1/pos/catalog/', {
      params: this.params(filters),
    });
  }

  getActiveShift(registerId: string): Observable<{ shift: PosShift | null }> {
    return this.http.get<{ shift: PosShift | null }>('/api/v1/pos/shifts/active/', {
      params: this.params({ register_id: registerId }),
    });
  }

  getShifts(filters: {
    branch_id?: string;
    register_id?: string;
    status?: string;
    page?: number;
    page_size?: number;
  }): Observable<PaginatedResponse<PosShift>> {
    return this.http.get<PaginatedResponse<PosShift>>('/api/v1/pos/shifts/', {
      params: this.params(filters),
    });
  }

  openShift(payload: {
    register_id: string;
    opening_float: string;
    idempotency_key: string;
  }): Observable<PosShift> {
    return this.http.post<PosShift>('/api/v1/pos/shifts/open/', payload);
  }

  closeShift(
    shiftId: string,
    payload: { counted_cash: string; discrepancy_note?: string; idempotency_key: string }
  ): Observable<PosShift> {
    return this.http.post<PosShift>(`/api/v1/pos/shifts/${shiftId}/close/`, payload);
  }

  getSales(filters: {
    branch_id?: string;
    status?: string;
    search?: string;
    page?: number;
    page_size?: number;
  }): Observable<PaginatedResponse<PosSale>> {
    return this.http.get<PaginatedResponse<PosSale>>('/api/v1/pos/sales/', {
      params: this.params(filters),
    });
  }

  getSale(id: string): Observable<PosSale> {
    return this.http.get<PosSale>(`/api/v1/pos/sales/${id}/`);
  }

  getSaleByKey(key: string): Observable<PosSale> {
    return this.http.get<PosSale>(`/api/v1/pos/sales/by-key/${encodeURIComponent(key)}/`);
  }

  createSale(payload: {
    shift_id: string;
    lines: Array<{ variant_id: string; qty: string }>;
    idempotency_key: string;
    notes?: string;
  }): Observable<PosSale> {
    return this.http.post<PosSale>('/api/v1/pos/sales/', payload);
  }

  addPayment(
    saleId: string,
    payload: {
      method: 'cash' | 'card';
      amount: string;
      tendered_amount?: string;
      auto_complete?: boolean;
      idempotency_key: string;
    }
  ): Observable<PosSale> {
    return this.http.post<PosSale>(`/api/v1/pos/sales/${saleId}/payments/`, payload);
  }

  completeSale(saleId: string, idempotencyKey: string): Observable<PosSale> {
    return this.http.post<PosSale>(`/api/v1/pos/sales/${saleId}/complete/`, {
      idempotency_key: idempotencyKey,
    });
  }

  cancelSale(saleId: string, reason: string, idempotencyKey: string): Observable<PosSale> {
    return this.http.post<PosSale>(`/api/v1/pos/sales/${saleId}/cancel/`, {
      reason,
      idempotency_key: idempotencyKey,
    });
  }

  getRefunds(filters: {
    branch_id?: string;
    status?: string;
    page?: number;
    page_size?: number;
  }): Observable<PaginatedResponse<PosRefund>> {
    return this.http.get<PaginatedResponse<PosRefund>>('/api/v1/pos/refunds/', {
      params: this.params(filters),
    });
  }

  createRefund(
    saleId: string,
    payload: {
      shift_id?: string;
      refund_method: 'cash' | 'card';
      reason: string;
      lines: Array<{ sale_line_id: string; qty: string }>;
      idempotency_key: string;
    }
  ): Observable<PosRefund> {
    return this.http.post<PosRefund>(`/api/v1/pos/sales/${saleId}/refund/`, payload);
  }

  approveRefund(refundId: string, idempotencyKey: string): Observable<PosRefund> {
    return this.http.post<PosRefund>(`/api/v1/pos/refunds/${refundId}/approve/`, {
      idempotency_key: idempotencyKey,
    });
  }

  rejectRefund(refundId: string, reason: string): Observable<PosRefund> {
    return this.http.post<PosRefund>(`/api/v1/pos/refunds/${refundId}/reject/`, { reason });
  }
}
