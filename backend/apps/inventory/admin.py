from django.contrib import admin

from .models import (
    InventoryCount,
    InventoryCountLine,
    StockAdjustment,
    StockAdjustmentLine,
    StockBalance,
    StockBatch,
    StockLocation,
    StockMovement,
    StockMovementBatchAllocation,
    StockReservation,
    StockTransfer,
    StockTransferLine,
)

for model in (
    StockLocation,
    StockBatch,
    StockMovement,
    StockMovementBatchAllocation,
    StockBalance,
    StockReservation,
    StockTransfer,
    StockTransferLine,
    StockAdjustment,
    StockAdjustmentLine,
    InventoryCount,
    InventoryCountLine,
):
    admin.site.register(model)
