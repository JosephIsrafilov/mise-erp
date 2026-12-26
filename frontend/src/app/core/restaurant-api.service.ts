import { HttpClient, HttpParams } from '@angular/common/http';
import { Injectable, inject, signal } from '@angular/core';
import { Observable } from 'rxjs';

import {
  CopilotResponse,
  DeviceKind,
  DiningZone,
  ForecastItem,
  KdsTicket,
  MenuMatrixItem,
  OrderType,
  RadarAlert,
  RecipeItem,
  RestaurantOrder,
  ScanInvoiceResponse,
  SkewerBatch,
  SkewerCandidate,
  TerminalMenuItem,
  TerminalSseEvent,
  UpsellItem,
  VoiceOrderResponse,
} from './restaurant.models';

export const DEVICE_TOKEN_KEY = 'mise_device_token';
export const DEVICE_BRANCH_KEY = 'mise_device_branch_id';
export const DEVICE_BRANCH_NAME_KEY = 'mise_device_branch_name';

export interface PinSwitchResponse {
  access: string;
  refresh: string;
  user: {
    id: string;
    email: string;
    full_name: string;
    preferred_language: 'ru' | 'az' | 'en';
    is_active: boolean;
    created_at: string;
    updated_at: string;
  };
  device_id: string;
  device_kind: DeviceKind;
  organization_id: string;
  company_id: string;
  company_name: string;
  currency: string;
  branch_id: string;
  branch_name: string;
  register_id: string | null;
  role_codes: string[];
  permissions: string[];
}

@Injectable({ providedIn: 'root' })
export class RestaurantApiService {
  private readonly http = inject(HttpClient);
  readonly deviceToken = signal<string>(localStorage.getItem(DEVICE_TOKEN_KEY) ?? '');

  getDeviceToken(): string {
    return localStorage.getItem(DEVICE_TOKEN_KEY) ?? '';
  }

  getDeviceBranchId(): string {
    return localStorage.getItem(DEVICE_BRANCH_KEY) ?? '';
  }

  getDeviceBranchName(): string {
    return localStorage.getItem(DEVICE_BRANCH_NAME_KEY) ?? '';
  }

  saveDeviceBinding(token: string, branchId: string, branchName: string): void {
    localStorage.setItem(DEVICE_TOKEN_KEY, token);
    localStorage.setItem(DEVICE_BRANCH_KEY, branchId);
    localStorage.setItem(DEVICE_BRANCH_NAME_KEY, branchName);
    this.deviceToken.set(token);
  }

  clearDeviceBinding(): void {
    localStorage.removeItem(DEVICE_TOKEN_KEY);
    localStorage.removeItem(DEVICE_BRANCH_KEY);
    localStorage.removeItem(DEVICE_BRANCH_NAME_KEY);
    this.deviceToken.set('');
  }

  pairDevice(payload: { branch_id: string; device_name: string; device_kind: DeviceKind }): Observable<{
    device_id: string;
    device_token: string;
    branch_id: string;
    branch_name: string;
    register_id: string | null;
  }> {
    return this.http.post<{
      device_id: string;
      device_token: string;
      branch_id: string;
      branch_name: string;
      register_id: string | null;
    }>('/api/v1/terminal/devices/pair/', payload);
  }

  pinSwitch(deviceToken: string, pin: string): Observable<PinSwitchResponse> {
    return this.http.post<PinSwitchResponse>('/api/v1/terminal/pin-switch/', {
      device_token: deviceToken,
      pin,
    });
  }

  managerOverride(payload: { branch_id: string; pin: string; action: 'void_after_prep' | 'refund_approve' }): Observable<{
    override_token: string;
    approver_id: string;
    approver_name: string;
    expires_in_seconds: number;
  }> {
    return this.http.post<{
      override_token: string;
      approver_id: string;
      approver_name: string;
      expires_in_seconds: number;
    }>('/api/v1/terminal/manager-override/', payload);
  }

  issueSseTicket(branchId: string): Observable<{ ticket: string; branch_id: string }> {
    return this.http.post<{ ticket: string; branch_id: string }>('/api/v1/terminal/events/ticket/', {
      branch_id: branchId,
    });
  }

  openBranchSse(branchId: string, onEvent: (ev: TerminalSseEvent) => void, onStatus?: (live: boolean) => void): () => void {
    let closed = false;
    let source: EventSource | null = null;
    let retryTimer: ReturnType<typeof setTimeout> | null = null;

    const connect = (): void => {
      if (closed) return;
      this.issueSseTicket(branchId).subscribe({
        next: ({ ticket }) => {
          if (closed) return;
          source = new EventSource(`/api/v1/terminal/events/?ticket=${encodeURIComponent(ticket)}`);
          source.onopen = () => onStatus?.(true);
          source.onmessage = (msg) => {
            try {
              onEvent(JSON.parse(msg.data) as TerminalSseEvent);
            } catch {
              // ignore malformed keepalive
            }
          };
          source.onerror = () => {
            onStatus?.(false);
            source?.close();
            source = null;
            if (!closed) {
              retryTimer = setTimeout(connect, 3500);
            }
          };
        },
        error: () => {
          onStatus?.(false);
          if (!closed) {
            retryTimer = setTimeout(connect, 5000);
          }
        },
      });
    };

    connect();
    return () => {
      closed = true;
      if (retryTimer) clearTimeout(retryTimer);
      source?.close();
    };
  }

  getCatalog(params: {
    branch_id?: string;
    register_id?: string;
    search?: string;
    category_id?: string;
    page_size?: number;
  }): Observable<{ count: number; results: TerminalMenuItem[] }> {
    let hp = new HttpParams().set('page_size', String(params.page_size ?? 80));
    if (params.register_id) hp = hp.set('register_id', params.register_id);
    if (params.branch_id) hp = hp.set('branch_id', params.branch_id);
    if (params.search) hp = hp.set('search', params.search);
    if (params.category_id) hp = hp.set('category_id', params.category_id);
    return this.http.get<{ count: number; results: TerminalMenuItem[] }>('/api/v1/pos/catalog/', { params: hp });
  }

  getTables(branchId: string): Observable<{ branch_id: string; zones: DiningZone[] }> {
    return this.http.get<{ branch_id: string; zones: DiningZone[] }>('/api/v1/restaurant/tables/', {
      params: { branch_id: branchId },
    });
  }

  getOrders(branchId: string, status: 'active' | 'all' = 'active'): Observable<RestaurantOrder[]> {
    return this.http.get<RestaurantOrder[]>('/api/v1/restaurant/orders/', {
      params: { branch_id: branchId, status },
    });
  }

  getOrder(orderId: string): Observable<RestaurantOrder> {
    return this.http.get<RestaurantOrder>(`/api/v1/restaurant/orders/${orderId}/`);
  }

  createOrder(payload: {
    branch_id: string;
    register_id?: string;
    table_id?: string | null;
    order_type: OrderType;
    guests_count?: number;
    send_to_kitchen?: boolean;
    idempotency_key: string;
    lines: {
      variant_id: string;
      qty: string;
      modifier_ids?: string[];
      guest_no?: number;
      course_no?: number;
      notes?: string;
    }[];
  }): Observable<RestaurantOrder> {
    return this.http.post<RestaurantOrder>('/api/v1/restaurant/orders/', payload);
  }

  addOrderLines(
    orderId: string,
    lines: { variant_id: string; qty: string; modifier_ids?: string[]; guest_no?: number; course_no?: number; notes?: string }[]
  ): Observable<RestaurantOrder> {
    return this.http.post<RestaurantOrder>(`/api/v1/restaurant/orders/${orderId}/lines/`, { lines });
  }

  sendToKitchen(orderId: string): Observable<RestaurantOrder> {
    return this.http.post<RestaurantOrder>(`/api/v1/restaurant/orders/${orderId}/send-to-kitchen/`, {});
  }

  voidLine(
    orderId: string,
    lineId: string,
    payload: { reason?: string; manager_override_token?: string }
  ): Observable<RestaurantOrder> {
    return this.http.post<RestaurantOrder>(`/api/v1/restaurant/orders/${orderId}/lines/${lineId}/void/`, payload);
  }

  checkoutOrder(
    orderId: string,
    payload: {
      mode: 'full' | 'by_guest' | 'by_lines';
      guest_no?: number;
      lines?: { order_line_id: string; qty: string }[];
      payments: { method: 'cash' | 'card'; amount: string; tendered_amount?: string }[];
      idempotency_key: string;
    }
  ): Observable<{
    sale_id: string;
    sale_number: string;
    queue_number: number;
    order_type: OrderType;
    order_status: string;
    total_amount: string;
    paid_cash: string;
    paid_card: string;
    cash_change: string;
    order: RestaurantOrder;
  }> {
    return this.http.post<{
      sale_id: string;
      sale_number: string;
      queue_number: number;
      order_type: OrderType;
      order_status: string;
      total_amount: string;
      paid_cash: string;
      paid_card: string;
      cash_change: string;
      order: RestaurantOrder;
    }>(`/api/v1/restaurant/orders/${orderId}/checkout/`, payload);
  }

  getKdsTickets(branchId: string, station = 'all'): Observable<{ branch_id: string; tickets: KdsTicket[] }> {
    return this.http.get<{ branch_id: string; tickets: KdsTicket[] }>('/api/v1/kds/tickets/', {
      params: { branch_id: branchId, station },
    });
  }

  updateKdsLineStatus(lineId: string, status: 'preparing' | 'ready' | 'served'): Observable<{
    line_id: string;
    order_id: string;
    kds_status: string;
    bom_shortfall: boolean;
  }> {
    return this.http.post<{
      line_id: string;
      order_id: string;
      kds_status: string;
      bom_shortfall: boolean;
    }>(`/api/v1/kds/lines/${lineId}/status/`, { status });
  }

  getSkewers(branchId: string): Observable<SkewerBatch[]> {
    return this.http.get<SkewerBatch[]>('/api/v1/restaurant/skewers/', { params: { branch_id: branchId } });
  }

  getSkewerCandidates(branchId: string): Observable<SkewerCandidate[]> {
    return this.http.get<SkewerCandidate[]>('/api/v1/restaurant/skewers/candidates/', { params: { branch_id: branchId } });
  }

  mountSkewer(payload: {
    branch_id: string;
    raw_variant_id: string;
    cooked_variant_id: string;
    raw_weight_kg: string;
    expected_yield_pct: string;
    notes?: string;
  }): Observable<SkewerBatch> {
    return this.http.post<SkewerBatch>('/api/v1/restaurant/skewers/mount/', payload);
  }

  closeSkewer(id: string, payload: { actual_leftover_kg: string; scrap_kg: string; notes?: string }): Observable<SkewerBatch> {
    return this.http.post<SkewerBatch>(`/api/v1/restaurant/skewers/${id}/close/`, payload);
  }

  getRecipes(branchId: string): Observable<RecipeItem[]> {
    return this.http.get<RecipeItem[]>('/api/v1/restaurant/recipes/', { params: { branch_id: branchId } });
  }

  createRecipe(payload: {
    branch_id: string;
    product_id: string;
    prep_station: string;
    prep_time_sec: number;
    lines: { ingredient_variant_id: string; qty: string; applies_on_order_type?: string | null }[];
    notes?: string;
  }): Observable<{ id: string; version: number }> {
    return this.http.post<{ id: string; version: number }>('/api/v1/restaurant/recipes/', payload);
  }

  getUpsell(branchId: string, variantIds: string[]): Observable<{ items: UpsellItem[] }> {
    return this.http.get<{ items: UpsellItem[] }>('/api/v1/terminal/upsell/', {
      params: { branch_id: branchId, variant_ids: variantIds.join(',') },
    });
  }

  getAlerts(branchId: string): Observable<{
    branch_id: string;
    total_alerts: number;
    high_severity_count: number;
    alerts: RadarAlert[];
  }> {
    return this.http.get<{
      branch_id: string;
      total_alerts: number;
      high_severity_count: number;
      alerts: RadarAlert[];
    }>('/api/v1/intelligence/alerts/', { params: { branch_id: branchId } });
  }

  getMenuMatrix(branchId: string): Observable<{
    branch_id: string;
    median_qty: string;
    median_unit_margin: string;
    items: MenuMatrixItem[];
  }> {
    return this.http.get<{
      branch_id: string;
      median_qty: string;
      median_unit_margin: string;
      items: MenuMatrixItem[];
    }>('/api/v1/intelligence/menu-matrix/', { params: { branch_id: branchId } });
  }

  getForecast(branchId: string, days = 3): Observable<{
    branch_id: string;
    horizon_days: number;
    items: ForecastItem[];
  }> {
    return this.http.get<{
      branch_id: string;
      horizon_days: number;
      items: ForecastItem[];
    }>('/api/v1/intelligence/procurement-forecast/', { params: { branch_id: branchId, days: String(days) } });
  }

  voiceOrder(payload: { branch_id: string; text_hint?: string; language?: string }): Observable<VoiceOrderResponse> {
    return this.http.post<VoiceOrderResponse>('/api/v1/ai/voice-order/', payload);
  }

  scanInvoice(payload: { branch_id: string; filename?: string; raw_text?: string }): Observable<ScanInvoiceResponse> {
    return this.http.post<ScanInvoiceResponse>('/api/v1/ai/scan-invoice/', payload);
  }

  askCopilot(payload: { branch_id: string; question: string; lang?: string }): Observable<CopilotResponse> {
    return this.http.post<CopilotResponse>('/api/v1/ai/owner-copilot/', payload);
  }
}
