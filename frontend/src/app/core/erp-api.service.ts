import { HttpClient, HttpParams } from '@angular/common/http';
import { Injectable, inject } from '@angular/core';
import { Observable } from 'rxjs';

import {
  AttributeDefinition,
  Brand,
  CatalogCategory,
  GoodsReceipt,
  InventoryCount,
  InventoryCountSnapshot,
  PaginatedResponse,
  PriceHistoryItem,
  PriceList,
  PriceListItem,
  ProductDetail,
  ProductListItem,
  PurchaseOrder,
  StockAdjustment,
  StockBalance,
  StockBatch,
  StockLocation,
  StockMovement,
  StockReservation,
  StockTransfer,
  Supplier,
  UnitConversion,
  UnitOfMeasure,
  VariantSearchItem,
} from './erp.models';

@Injectable({ providedIn: 'root' })
export class ErpApiService {
  private readonly http = inject(HttpClient);

  private params(obj: Record<string, string | number | boolean | null | undefined>): HttpParams {
    let p = new HttpParams();
    for (const [k, v] of Object.entries(obj)) {
      if (v !== null && v !== undefined && v !== '') p = p.set(k, String(v));
    }
    return p;
  }

  // ---- Catalog ----
  getProducts(filters: {
    company_id: string;
    branch_id?: string;
    search?: string;
    product_type?: string;
    category_id?: string;
    brand_id?: string;
    is_archived?: string;
    low_stock?: string;
    ordering?: string;
    page?: number;
    page_size?: number;
  }): Observable<PaginatedResponse<ProductListItem>> {
    return this.http.get<PaginatedResponse<ProductListItem>>('/api/v1/catalog/products/', {
      params: this.params(filters),
    });
  }

  searchVariants(filters: {
    company_id: string;
    search?: string;
    page?: number;
    page_size?: number;
  }): Observable<PaginatedResponse<VariantSearchItem>> {
    return this.http.get<PaginatedResponse<VariantSearchItem>>('/api/v1/catalog/variants/search/', {
      params: this.params(filters),
    });
  }

  getProduct(id: string, branchId?: string): Observable<ProductDetail> {
    return this.http.get<ProductDetail>(`/api/v1/catalog/products/${id}/`, {
      params: this.params({ branch_id: branchId }),
    });
  }

  createProduct(payload: Record<string, unknown>): Observable<ProductDetail> {
    return this.http.post<ProductDetail>('/api/v1/catalog/products/', payload);
  }

  updateProduct(id: string, payload: Record<string, unknown>): Observable<ProductDetail> {
    return this.http.patch<ProductDetail>(`/api/v1/catalog/products/${id}/`, payload);
  }

  archiveProduct(id: string): Observable<void> {
    return this.http.delete<void>(`/api/v1/catalog/products/${id}/`);
  }

  bulkUpdateProducts(payload: Record<string, unknown>): Observable<{ updated_count: number }> {
    return this.http.post<{ updated_count: number }>('/api/v1/catalog/products/bulk-update/', payload);
  }

  addVariant(productId: string, payload: Record<string, unknown>): Observable<unknown> {
    return this.http.post(`/api/v1/catalog/products/${productId}/variants/`, payload);
  }

  addBarcode(productId: string, payload: Record<string, unknown>): Observable<unknown> {
    return this.http.post(`/api/v1/catalog/products/${productId}/barcodes/`, payload);
  }

  upsertAttributeValue(productId: string, payload: Record<string, unknown>): Observable<unknown> {
    return this.http.post(`/api/v1/catalog/products/${productId}/attributes/`, payload);
  }

  getCategories(companyId: string): Observable<CatalogCategory[]> {
    return this.http.get<CatalogCategory[]>('/api/v1/catalog/categories/', {
      params: this.params({ company_id: companyId }),
    });
  }

  createCategory(payload: Record<string, unknown>): Observable<CatalogCategory> {
    return this.http.post<CatalogCategory>('/api/v1/catalog/categories/', payload);
  }

  updateCategory(id: string, payload: Record<string, unknown>): Observable<CatalogCategory> {
    return this.http.patch<CatalogCategory>(`/api/v1/catalog/categories/${id}/`, payload);
  }

  getBrands(companyId: string): Observable<Brand[]> {
    return this.http.get<Brand[]>('/api/v1/catalog/brands/', {
      params: this.params({ company_id: companyId }),
    });
  }

  createBrand(payload: Record<string, unknown>): Observable<Brand> {
    return this.http.post<Brand>('/api/v1/catalog/brands/', payload);
  }

  updateBrand(id: string, payload: Record<string, unknown>): Observable<Brand> {
    return this.http.patch<Brand>(`/api/v1/catalog/brands/${id}/`, payload);
  }

  getAttributes(companyId: string): Observable<AttributeDefinition[]> {
    return this.http.get<AttributeDefinition[]>('/api/v1/catalog/attributes/', {
      params: this.params({ company_id: companyId }),
    });
  }

  createAttribute(payload: Record<string, unknown>): Observable<AttributeDefinition> {
    return this.http.post<AttributeDefinition>('/api/v1/catalog/attributes/', payload);
  }

  updateAttribute(id: string, payload: Record<string, unknown>): Observable<AttributeDefinition> {
    return this.http.patch<AttributeDefinition>(`/api/v1/catalog/attributes/${id}/`, payload);
  }

  getUoms(companyId: string): Observable<UnitOfMeasure[]> {
    return this.http.get<UnitOfMeasure[]>('/api/v1/catalog/uoms/', {
      params: this.params({ company_id: companyId }),
    });
  }

  createUom(payload: Record<string, unknown>): Observable<UnitOfMeasure> {
    return this.http.post<UnitOfMeasure>('/api/v1/catalog/uoms/', payload);
  }

  getUomConversions(companyId: string): Observable<UnitConversion[]> {
    return this.http.get<UnitConversion[]>('/api/v1/catalog/uom-conversions/', {
      params: this.params({ company_id: companyId }),
    });
  }

  createUomConversion(payload: Record<string, unknown>): Observable<UnitConversion> {
    return this.http.post<UnitConversion>('/api/v1/catalog/uom-conversions/', payload);
  }

  getPriceLists(companyId: string): Observable<PriceList[]> {
    return this.http.get<PriceList[]>('/api/v1/catalog/price-lists/', {
      params: this.params({ company_id: companyId }),
    });
  }

  createPriceList(payload: Record<string, unknown>): Observable<PriceList> {
    return this.http.post<PriceList>('/api/v1/catalog/price-lists/', payload);
  }

  getPriceListItems(priceListId: string): Observable<PriceListItem[]> {
    return this.http.get<PriceListItem[]>(`/api/v1/catalog/price-lists/${priceListId}/items/`);
  }

  createPriceListItem(priceListId: string, payload: Record<string, unknown>): Observable<PriceListItem> {
    return this.http.post<PriceListItem>(`/api/v1/catalog/price-lists/${priceListId}/items/`, payload);
  }

  // ---- Inventory ----
  getLocations(branchId?: string, warehouseId?: string): Observable<StockLocation[]> {
    return this.http.get<StockLocation[]>('/api/v1/inventory/locations/', {
      params: this.params({ branch_id: branchId, warehouse_id: warehouseId }),
    });
  }

  getBalances(filters: {
    branch_id?: string;
    warehouse_id?: string;
    location_type?: string;
    variant_ids?: string;
    search?: string;
    low_stock?: string;
    page?: number;
    page_size?: number;
  }): Observable<PaginatedResponse<StockBalance>> {
    return this.http.get<PaginatedResponse<StockBalance>>('/api/v1/inventory/balances/', {
      params: this.params(filters),
    });
  }

  getBatches(filters: {
    branch_id?: string;
    warehouse_id?: string;
    variant_id?: string;
    only_available?: string;
    page?: number;
  }): Observable<PaginatedResponse<StockBatch>> {
    return this.http.get<PaginatedResponse<StockBatch>>('/api/v1/inventory/batches/', {
      params: this.params(filters),
    });
  }

  getMovements(filters: {
    branch_id?: string;
    warehouse_id?: string;
    movement_type?: string;
    search?: string;
    page?: number;
    page_size?: number;
  }): Observable<PaginatedResponse<StockMovement>> {
    return this.http.get<PaginatedResponse<StockMovement>>('/api/v1/inventory/movements/', {
      params: this.params(filters),
    });
  }

  getReservations(branchId?: string): Observable<StockReservation[]> {
    return this.http.get<StockReservation[]>('/api/v1/inventory/reservations/', {
      params: this.params({ branch_id: branchId }),
    });
  }

  directReceive(payload: Record<string, unknown>): Observable<unknown> {
    return this.http.post('/api/v1/inventory/receive/', payload);
  }

  directIssue(payload: Record<string, unknown>): Observable<unknown> {
    return this.http.post('/api/v1/inventory/issue/', payload);
  }

  createReservation(payload: Record<string, unknown>): Observable<StockReservation> {
    return this.http.post<StockReservation>('/api/v1/inventory/reservations/', payload);
  }

  releaseReservation(id: string): Observable<StockReservation> {
    return this.http.post<StockReservation>(`/api/v1/inventory/reservations/${id}/release/`, {});
  }

  rebuildBalances(): Observable<{ rebuilt_balances: number }> {
    return this.http.post<{ rebuilt_balances: number }>('/api/v1/inventory/rebuild-balances/', {});
  }

  getTransfers(branchId?: string): Observable<StockTransfer[]> {
    return this.http.get<StockTransfer[]>('/api/v1/inventory/transfers/', {
      params: this.params({ branch_id: branchId }),
    });
  }

  createTransfer(payload: Record<string, unknown>): Observable<StockTransfer> {
    return this.http.post<StockTransfer>('/api/v1/inventory/transfers/', payload);
  }

  postTransfer(id: string): Observable<StockTransfer> {
    return this.http.post<StockTransfer>(`/api/v1/inventory/transfers/${id}/post/`, {});
  }

  receiveTransfer(id: string): Observable<StockTransfer> {
    return this.http.post<StockTransfer>(`/api/v1/inventory/transfers/${id}/receive/`, {});
  }

  getAdjustments(branchId?: string): Observable<StockAdjustment[]> {
    return this.http.get<StockAdjustment[]>('/api/v1/inventory/adjustments/', {
      params: this.params({ branch_id: branchId }),
    });
  }

  createAdjustment(payload: Record<string, unknown>): Observable<StockAdjustment> {
    return this.http.post<StockAdjustment>('/api/v1/inventory/adjustments/', payload);
  }

  postAdjustment(id: string): Observable<StockAdjustment> {
    return this.http.post<StockAdjustment>(`/api/v1/inventory/adjustments/${id}/post/`, {});
  }

  getCounts(branchId?: string): Observable<InventoryCount[]> {
    return this.http.get<InventoryCount[]>('/api/v1/inventory/counts/', {
      params: this.params({ branch_id: branchId }),
    });
  }

  createCountSnapshot(payload: { warehouse: string; location?: string; variant_ids?: string[]; notes?: string }): Observable<InventoryCountSnapshot> {
    return this.http.post<InventoryCountSnapshot>('/api/v1/inventory/counts/snapshot/', payload);
  }

  createCount(payload: Record<string, unknown>): Observable<InventoryCount> {
    return this.http.post<InventoryCount>('/api/v1/inventory/counts/', payload);
  }

  postCount(id: string): Observable<InventoryCount> {
    return this.http.post<InventoryCount>(`/api/v1/inventory/counts/${id}/post/`, {});
  }

  // ---- Purchasing ----
  getSuppliers(companyId: string, search?: string): Observable<Supplier[]> {
    return this.http.get<Supplier[]>('/api/v1/purchasing/suppliers/', {
      params: this.params({ company_id: companyId, search }),
    });
  }

  createSupplier(payload: Record<string, unknown>): Observable<Supplier> {
    return this.http.post<Supplier>('/api/v1/purchasing/suppliers/', payload);
  }

  updateSupplier(id: string, payload: Record<string, unknown>): Observable<Supplier> {
    return this.http.patch<Supplier>(`/api/v1/purchasing/suppliers/${id}/`, payload);
  }

  getPurchaseOrders(filters: {
    company_id: string;
    branch_id?: string;
    status?: string;
    supplier_id?: string;
    page?: number;
  }): Observable<PaginatedResponse<PurchaseOrder>> {
    return this.http.get<PaginatedResponse<PurchaseOrder>>('/api/v1/purchasing/purchase-orders/', {
      params: this.params(filters),
    });
  }

  createPurchaseOrder(payload: Record<string, unknown>): Observable<PurchaseOrder> {
    return this.http.post<PurchaseOrder>('/api/v1/purchasing/purchase-orders/', payload);
  }

  getGoodsReceipts(filters: {
    company_id: string;
    branch_id?: string;
    status?: string;
    purchase_order_id?: string;
    page?: number;
  }): Observable<PaginatedResponse<GoodsReceipt>> {
    return this.http.get<PaginatedResponse<GoodsReceipt>>('/api/v1/purchasing/goods-receipts/', {
      params: this.params(filters),
    });
  }

  createGoodsReceipt(payload: Record<string, unknown>): Observable<GoodsReceipt> {
    return this.http.post<GoodsReceipt>('/api/v1/purchasing/goods-receipts/', payload);
  }

  postGoodsReceipt(id: string): Observable<GoodsReceipt> {
    return this.http.post<GoodsReceipt>(`/api/v1/purchasing/goods-receipts/${id}/post/`, {});
  }

  getPriceHistory(filters: {
    company_id: string;
    variant_id?: string;
    supplier_id?: string;
    search?: string;
    page?: number;
  }): Observable<PaginatedResponse<PriceHistoryItem>> {
    return this.http.get<PaginatedResponse<PriceHistoryItem>>('/api/v1/purchasing/price-history/', {
      params: this.params(filters),
    });
  }
}
