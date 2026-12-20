from django.contrib import admin

from .models import GoodsReceipt, GoodsReceiptLine, PurchaseOrder, PurchaseOrderLine, Supplier, SupplierContact

for model in (Supplier, SupplierContact, PurchaseOrder, PurchaseOrderLine, GoodsReceipt, GoodsReceiptLine):
    admin.site.register(model)
