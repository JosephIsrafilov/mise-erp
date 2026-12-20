from django.urls import path

from .views import (
    GoodsReceiptListCreateView,
    GoodsReceiptPostView,
    PriceHistoryListView,
    PurchaseOrderDetailView,
    PurchaseOrderListCreateView,
    SupplierContactCreateView,
    SupplierDetailView,
    SupplierListCreateView,
)

urlpatterns = [
    path("suppliers/", SupplierListCreateView.as_view(), name="purch-supplier-list"),
    path("suppliers/<uuid:pk>/", SupplierDetailView.as_view(), name="purch-supplier-detail"),
    path("suppliers/<uuid:supplier_id>/contacts/", SupplierContactCreateView.as_view(), name="purch-supplier-contacts"),
    path("purchase-orders/", PurchaseOrderListCreateView.as_view(), name="purch-po-list"),
    path("purchase-orders/<uuid:pk>/", PurchaseOrderDetailView.as_view(), name="purch-po-detail"),
    path("goods-receipts/", GoodsReceiptListCreateView.as_view(), name="purch-grn-list"),
    path("goods-receipts/<uuid:pk>/post/", GoodsReceiptPostView.as_view(), name="purch-grn-post"),
    path("price-history/", PriceHistoryListView.as_view(), name="purch-price-history"),
]
