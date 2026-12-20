from django.contrib import admin

from .models import (
    AttributeDefinition,
    AttributeValue,
    Barcode,
    Brand,
    Category,
    PriceList,
    PriceListItem,
    Product,
    ProductImage,
    ProductVariant,
    UnitConversion,
    UnitOfMeasure,
)

for model in (
    UnitOfMeasure,
    UnitConversion,
    Brand,
    Category,
    AttributeDefinition,
    Product,
    ProductVariant,
    AttributeValue,
    Barcode,
    PriceList,
    PriceListItem,
    ProductImage,
):
    admin.site.register(model)
