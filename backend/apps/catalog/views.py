"""Server-isolated, RBAC-guarded REST API views for Mise Product Catalog."""

from __future__ import annotations

from decimal import ROUND_HALF_UP, Decimal

from django.core.exceptions import ValidationError as DjangoValidationError
from django.db import transaction
from django.db.models import CharField, Count, DecimalField, Exists, F, OuterRef, Q, Subquery, Sum, Value
from django.db.models.functions import Coalesce
from django.shortcuts import get_object_or_404
from drf_spectacular.utils import extend_schema
from rest_framework import status
from rest_framework.exceptions import PermissionDenied, ValidationError
from rest_framework.permissions import IsAuthenticated
from rest_framework.response import Response
from rest_framework.views import APIView

from apps.audit.services import record_audit_event
from apps.common.pagination import StandardPagination
from apps.rbac.services import user_has_permission
from apps.tenancy.access import assert_branch_access, assert_company_access, get_accessible_companies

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
    ProductType,
    ProductVariant,
    UnitConversion,
    UnitOfMeasure,
)
from .serializers import (
    AttributeDefinitionSerializer,
    AttributeValueSerializer,
    BarcodeSerializer,
    BrandSerializer,
    CategorySerializer,
    PriceListItemSerializer,
    PriceListSerializer,
    ProductBulkUpdateSerializer,
    ProductImageSerializer,
    ProductListSerializer,
    ProductSerializer,
    ProductVariantSerializer,
    UnitConversionSerializer,
    UnitOfMeasureSerializer,
)


def _require_company_perm(user, company_id, perm_code: str, *, request=None):
    company = assert_company_access(user, company_id, request=request)
    if not user_has_permission(user, perm_code, organization_id=company.organization_id):
        record_audit_event(
            action="access.denied",
            actor=user,
            company=company,
            resource_type="catalog",
            resource_id=str(company.id),
            metadata={"missing_permission": perm_code},
            request=request,
        )
        raise PermissionDenied(f"Permission '{perm_code}' is required.")
    return company


def _resolve_scope_companies(user, company_id: str | None, perm_code: str, *, request=None):
    if company_id:
        return [_require_company_perm(user, company_id, perm_code, request=request)]
    companies = list(get_accessible_companies(user))
    allowed = [c for c in companies if user_has_permission(user, perm_code, organization_id=c.organization_id)]
    if companies and not allowed:
        raise PermissionDenied(f"Permission '{perm_code}' is required.")
    return allowed


def _can_view_cost(user, organization_id) -> bool:
    return user_has_permission(user, "finance.view_cost", organization_id=organization_id)


def _handle_django_validation(exc: DjangoValidationError):
    if hasattr(exc, "message_dict"):
        raise ValidationError(exc.message_dict)
    raise ValidationError({"detail": exc.messages})


class _CompanyListCreateView(APIView):
    permission_classes = [IsAuthenticated]
    model = None
    serializer_class = None
    view_perm = "catalog.view"
    manage_perm = "catalog.manage"
    audit_prefix = "catalog.item"

    def get_queryset(self, companies):
        return self.model.objects.filter(company__in=companies)

    def get(self, request):
        companies = _resolve_scope_companies(request.user, request.query_params.get("company_id"), self.view_perm, request=request)
        qs = self.get_queryset(companies)
        search = request.query_params.get("search", "").strip()
        if search and hasattr(self.model, "name"):
            qs = qs.filter(name__icontains=search)
        include_inactive = request.query_params.get("include_inactive") == "true"
        if not include_inactive and hasattr(self.model, "is_active"):
            qs = qs.filter(is_active=True)
        return Response(self.serializer_class(qs, many=True).data)

    def post(self, request):
        company_id = request.data.get("company")
        if not company_id:
            raise ValidationError({"company": "company is required."})
        company = _require_company_perm(request.user, company_id, self.manage_perm, request=request)
        serializer = self.serializer_class(data=request.data)
        serializer.is_valid(raise_exception=True)
        try:
            obj = serializer.save(company=company, organization=company.organization)
        except DjangoValidationError as exc:
            _handle_django_validation(exc)
        record_audit_event(
            action=f"{self.audit_prefix}_created",
            actor=request.user,
            company=company,
            resource_type=self.model._meta.model_name,
            resource_id=str(obj.id),
            request=request,
        )
        return Response(self.serializer_class(obj).data, status=status.HTTP_201_CREATED)


class _CompanyDetailView(APIView):
    permission_classes = [IsAuthenticated]
    model = None
    serializer_class = None
    view_perm = "catalog.view"
    manage_perm = "catalog.manage"
    audit_prefix = "catalog.item"

    def _get_obj(self, request, pk, perm_code: str):
        obj = get_object_or_404(self.model, pk=pk)
        _require_company_perm(request.user, obj.company_id, perm_code, request=request)
        return obj

    def get(self, request, pk):
        obj = self._get_obj(request, pk, self.view_perm)
        return Response(self.serializer_class(obj).data)

    def patch(self, request, pk):
        obj = self._get_obj(request, pk, self.manage_perm)
        serializer = self.serializer_class(obj, data=request.data, partial=True)
        serializer.is_valid(raise_exception=True)
        try:
            obj = serializer.save()
        except DjangoValidationError as exc:
            _handle_django_validation(exc)
        record_audit_event(
            action=f"{self.audit_prefix}_updated",
            actor=request.user,
            company=obj.company,
            resource_type=self.model._meta.model_name,
            resource_id=str(obj.id),
            request=request,
        )
        return Response(self.serializer_class(obj).data)

    def delete(self, request, pk):
        obj = self._get_obj(request, pk, self.manage_perm)
        company = obj.company
        if hasattr(obj, "is_active"):
            obj.is_active = False
            obj.save(update_fields=["is_active", "updated_at"])
        else:
            obj.delete()
        record_audit_event(
            action=f"{self.audit_prefix}_deactivated",
            actor=request.user,
            company=company,
            resource_type=self.model._meta.model_name,
            resource_id=str(pk),
            request=request,
        )
        return Response(status=status.HTTP_204_NO_CONTENT)


class UnitOfMeasureListCreateView(_CompanyListCreateView):
    model = UnitOfMeasure
    serializer_class = UnitOfMeasureSerializer
    audit_prefix = "catalog.uom"


class UnitOfMeasureDetailView(_CompanyDetailView):
    model = UnitOfMeasure
    serializer_class = UnitOfMeasureSerializer
    audit_prefix = "catalog.uom"


class UnitConversionListCreateView(_CompanyListCreateView):
    model = UnitConversion
    serializer_class = UnitConversionSerializer
    audit_prefix = "catalog.uom_conversion"

    def get_queryset(self, companies):
        return super().get_queryset(companies).select_related("from_uom", "to_uom")


class BrandListCreateView(_CompanyListCreateView):
    model = Brand
    serializer_class = BrandSerializer
    audit_prefix = "catalog.brand"


class BrandDetailView(_CompanyDetailView):
    model = Brand
    serializer_class = BrandSerializer
    audit_prefix = "catalog.brand"


class CategoryListCreateView(_CompanyListCreateView):
    model = Category
    serializer_class = CategorySerializer
    audit_prefix = "catalog.category"

    def get_queryset(self, companies):
        return super().get_queryset(companies).select_related("parent")


class CategoryDetailView(_CompanyDetailView):
    model = Category
    serializer_class = CategorySerializer
    audit_prefix = "catalog.category"


class AttributeDefinitionListCreateView(_CompanyListCreateView):
    model = AttributeDefinition
    serializer_class = AttributeDefinitionSerializer
    audit_prefix = "catalog.attribute"


class AttributeDefinitionDetailView(_CompanyDetailView):
    model = AttributeDefinition
    serializer_class = AttributeDefinitionSerializer
    audit_prefix = "catalog.attribute"


class PriceListListCreateView(_CompanyListCreateView):
    model = PriceList
    serializer_class = PriceListSerializer
    audit_prefix = "catalog.price_list"

    def get_queryset(self, companies):
        return super().get_queryset(companies).select_related("branch")


class PriceListDetailView(_CompanyDetailView):
    model = PriceList
    serializer_class = PriceListSerializer
    audit_prefix = "catalog.price_list"


class PriceListItemListCreateView(APIView):
    permission_classes = [IsAuthenticated]

    def get(self, request, price_list_id):
        pl = get_object_or_404(PriceList, pk=price_list_id)
        _require_company_perm(request.user, pl.company_id, "catalog.view", request=request)
        items = pl.items.select_related("product", "variant").all()
        return Response(PriceListItemSerializer(items, many=True).data)

    def post(self, request, price_list_id):
        pl = get_object_or_404(PriceList, pk=price_list_id)
        _require_company_perm(request.user, pl.company_id, "catalog.manage", request=request)
        payload = {**request.data, "price_list": str(pl.id)}
        serializer = PriceListItemSerializer(data=payload)
        serializer.is_valid(raise_exception=True)
        try:
            item = serializer.save(company=pl.company, organization=pl.organization)
        except DjangoValidationError as exc:
            _handle_django_validation(exc)
        return Response(PriceListItemSerializer(item).data, status=status.HTTP_201_CREATED)


def _annotate_product_stock(qs, branch=None):
    """Annotate variants_count and explicit branch MAIN-zone stock (or null if branch_id omitted)."""
    from apps.inventory.models import LocationType, StockBalance

    variants_subq = (
        ProductVariant.objects.filter(product=OuterRef("pk"))
        .values("product")
        .annotate(cnt=Count("id"))
        .values("cnt")[:1]
    )
    qs = qs.annotate(variants_count=Coalesce(Subquery(variants_subq), Value(0)))

    if branch is None:
        return qs.annotate(
            stock_scope=Value("unspecified", output_field=CharField()),
            stock_branch_id=Value(None, output_field=CharField()),
            stock_on_hand=Value(None, output_field=DecimalField(max_digits=18, decimal_places=4)),
            stock_reserved=Value(None, output_field=DecimalField(max_digits=18, decimal_places=4)),
            stock_available=Value(None, output_field=DecimalField(max_digits=18, decimal_places=4)),
        )

    on_hand_subq = (
        StockBalance.objects.filter(
            product=OuterRef("pk"),
            branch=branch,
            location__location_type=LocationType.MAIN,
        )
        .values("product")
        .annotate(total=Sum("on_hand_qty"))
        .values("total")[:1]
    )
    reserved_subq = (
        StockBalance.objects.filter(
            product=OuterRef("pk"),
            branch=branch,
            location__location_type=LocationType.MAIN,
        )
        .values("product")
        .annotate(total=Sum("reserved_qty"))
        .values("total")[:1]
    )
    zero_dec = Value(Decimal("0.0000"), output_field=DecimalField(max_digits=18, decimal_places=4))
    qs = qs.annotate(
        stock_scope=Value("branch_main", output_field=CharField()),
        stock_branch_id=Value(str(branch.id), output_field=CharField()),
        stock_on_hand=Coalesce(Subquery(on_hand_subq), zero_dec, output_field=DecimalField(max_digits=18, decimal_places=4)),
        stock_reserved=Coalesce(Subquery(reserved_subq), zero_dec, output_field=DecimalField(max_digits=18, decimal_places=4)),
    )
    return qs.annotate(stock_available=F("stock_on_hand") - F("stock_reserved"))


class ProductListCreateView(APIView):
    permission_classes = [IsAuthenticated]

    @extend_schema(responses={200: ProductListSerializer(many=True)})
    def get(self, request):
        branch_id = request.query_params.get("branch_id")
        company_id = request.query_params.get("company_id")
        branch = None
        if branch_id:
            branch = assert_branch_access(request.user, branch_id, request=request)
            if company_id and str(branch.company_id) != str(company_id):
                raise ValidationError({"branch_id": "Branch does not belong to the specified company."})
            companies = [_require_company_perm(request.user, branch.company_id, "catalog.view", request=request)]
        else:
            companies = _resolve_scope_companies(
                request.user, company_id, "catalog.view", request=request
            )
        include_cost = all(_can_view_cost(request.user, c.organization_id) for c in companies) if companies else False

        qs = (
            Product.objects.filter(company__in=companies)
            .select_related("category", "brand", "base_uom")
            .prefetch_related("barcodes", "variants")
        )
        qs = _annotate_product_stock(qs, branch=branch)

        # Filters
        search = request.query_params.get("search", "").strip()
        if search:
            qs = qs.filter(
                Q(name__icontains=search)
                | Q(sku__icontains=search)
                | Q(barcodes__code__icontains=search)
                | Q(variants__sku__icontains=search)
                | Q(variants__name__icontains=search)
            ).distinct()
        product_type = request.query_params.get("product_type")
        if product_type:
            qs = qs.filter(product_type=product_type)
        category_id = request.query_params.get("category_id")
        if category_id:
            qs = qs.filter(Q(category_id=category_id) | Q(category__parent_id=category_id))
        brand_id = request.query_params.get("brand_id")
        if brand_id:
            qs = qs.filter(brand_id=brand_id)
        archived = request.query_params.get("is_archived")
        if archived == "true":
            qs = qs.filter(is_archived=True)
        elif archived != "all":
            qs = qs.filter(is_archived=False)
        low_stock = request.query_params.get("low_stock")
        if low_stock == "true":
            if branch is None:
                raise ValidationError({"branch_id": "branch_id is required when filtering by low_stock=true."})
            from apps.inventory.models import LocationType, StockBalance

            low_bal_exists = StockBalance.objects.filter(
                product=OuterRef("pk"),
                branch=branch,
                location__location_type=LocationType.MAIN,
            ).filter(
                Q(variant__min_stock_qty__gt=0, on_hand_qty__lt=F("variant__min_stock_qty"))
                | Q(
                    variant__min_stock_qty__isnull=True,
                    product__min_stock_qty__gt=0,
                    on_hand_qty__lt=F("product__min_stock_qty"),
                )
            )
            qs = qs.filter(track_inventory=True).filter(Exists(low_bal_exists))

        ordering = request.query_params.get("ordering", "name")
        allowed_orderings = {
            "name", "-name", "sku", "-sku", "retail_price", "-retail_price",
            "updated_at", "-updated_at",
        }
        if branch is not None:
            allowed_orderings |= {"stock_on_hand", "-stock_on_hand", "stock_available", "-stock_available"}
        if ordering in allowed_orderings:
            qs = qs.order_by(ordering)
        else:
            qs = qs.order_by("name")

        paginator = StandardPagination()
        page = paginator.paginate_queryset(qs, request)
        serializer = ProductListSerializer(page, many=True, context={"include_cost": include_cost})
        return paginator.get_paginated_response(serializer.data)

    @extend_schema(request=ProductSerializer, responses={201: ProductSerializer})
    @transaction.atomic
    def post(self, request):
        company_id = request.data.get("company")
        if not company_id:
            raise ValidationError({"company": "company is required."})
        company = _require_company_perm(request.user, company_id, "catalog.manage", request=request)
        serializer = ProductSerializer(data=request.data)
        serializer.is_valid(raise_exception=True)
        try:
            product = serializer.save(company=company, organization=company.organization)
        except DjangoValidationError as exc:
            _handle_django_validation(exc)

        # Ensure every product has at least one default variant for uniform stock/POS targeting.
        default_var = ProductVariant.objects.create(
            organization=company.organization,
            company=company,
            product=product,
            name=product.name,
            sku=product.sku,
            is_default=True,
        )
        initial_barcode = request.data.get("barcode")
        if initial_barcode:
            Barcode.objects.create(
                organization=company.organization,
                company=company,
                product=product,
                variant=default_var,
                code=str(initial_barcode).strip(),
                is_primary=True,
            )

        record_audit_event(
            action="catalog.product_created",
            actor=request.user,
            company=company,
            resource_type="product",
            resource_id=str(product.id),
            metadata={"sku": product.sku, "product_type": product.product_type},
            request=request,
        )
        include_cost = _can_view_cost(request.user, company.organization_id)
        return Response(
            ProductSerializer(product, context={"include_cost": include_cost}).data,
            status=status.HTTP_201_CREATED,
        )


class ProductDetailView(APIView):
    permission_classes = [IsAuthenticated]

    def _get_product(self, request, pk, perm_code: str):
        branch_id = request.query_params.get("branch_id")
        branch = None
        if branch_id:
            branch = assert_branch_access(request.user, branch_id, request=request)
        base_qs = Product.objects.select_related("category", "brand", "base_uom").prefetch_related(
            "variants__barcodes",
            "variants__attribute_values__attribute",
            "barcodes",
            "images",
            "attribute_values__attribute",
        )
        base_qs = _annotate_product_stock(base_qs, branch=branch)
        product = get_object_or_404(base_qs, pk=pk)
        _require_company_perm(request.user, product.company_id, perm_code, request=request)
        if branch is not None and branch.company_id != product.company_id:
            raise ValidationError({"branch_id": "Branch does not belong to the product's company."})
        return product

    def get(self, request, pk):
        product = self._get_product(request, pk, "catalog.view")
        include_cost = _can_view_cost(request.user, product.organization_id)
        return Response(ProductSerializer(product, context={"include_cost": include_cost}).data)

    def patch(self, request, pk):
        product = self._get_product(request, pk, "catalog.manage")
        serializer = ProductSerializer(product, data=request.data, partial=True)
        serializer.is_valid(raise_exception=True)
        try:
            product = serializer.save()
        except DjangoValidationError as exc:
            _handle_django_validation(exc)
        record_audit_event(
            action="catalog.product_updated",
            actor=request.user,
            company=product.company,
            resource_type="product",
            resource_id=str(product.id),
            metadata={"sku": product.sku, "fields": sorted(request.data.keys())},
            request=request,
        )
        include_cost = _can_view_cost(request.user, product.organization_id)
        return Response(ProductSerializer(product, context={"include_cost": include_cost}).data)

    def delete(self, request, pk):
        product = self._get_product(request, pk, "catalog.manage")
        product.is_archived = True
        product.save(update_fields=["is_archived", "updated_at"])
        record_audit_event(
            action="catalog.product_archived",
            actor=request.user,
            company=product.company,
            resource_type="product",
            resource_id=str(product.id),
            metadata={"sku": product.sku},
            request=request,
        )
        return Response(status=status.HTTP_204_NO_CONTENT)


class ProductBulkUpdateView(APIView):
    permission_classes = [IsAuthenticated]

    @transaction.atomic
    def post(self, request):
        serializer = ProductBulkUpdateSerializer(data=request.data)
        serializer.is_valid(raise_exception=True)
        data = serializer.validated_data
        company = _require_company_perm(request.user, data["company_id"], "catalog.manage", request=request)
        qs = Product.objects.select_for_update().filter(company=company, id__in=data["product_ids"])
        updated = 0
        delta_pct = data.get("retail_price_delta_percent")
        for prod in qs:
            if "is_archived" in data:
                prod.is_archived = data["is_archived"]
            if "category" in data:
                prod.category_id = data["category"]
            if "brand" in data:
                prod.brand_id = data["brand"]
            if "min_stock_qty" in data:
                prod.min_stock_qty = data["min_stock_qty"]
            if delta_pct is not None and prod.retail_price > 0:
                factor = Decimal("1") + (delta_pct / Decimal("100"))
                prod.retail_price = (prod.retail_price * factor).quantize(Decimal("0.01"), rounding=ROUND_HALF_UP)
                if prod.min_price > prod.retail_price:
                    prod.min_price = prod.retail_price
            prod.save()
            updated += 1
        record_audit_event(
            action="catalog.products_bulk_updated",
            actor=request.user,
            company=company,
            resource_type="product",
            resource_id=str(company.id),
            metadata={"updated_count": updated, "fields": sorted(data.keys())},
            request=request,
        )
        return Response({"updated_count": updated})


class ProductVariantListCreateView(APIView):
    permission_classes = [IsAuthenticated]

    def get(self, request, product_id):
        product = get_object_or_404(Product, pk=product_id)
        _require_company_perm(request.user, product.company_id, "catalog.view", request=request)
        include_cost = _can_view_cost(request.user, product.organization_id)
        variants = product.variants.prefetch_related("barcodes", "attribute_values__attribute").all()
        return Response(ProductVariantSerializer(variants, many=True, context={"include_cost": include_cost}).data)

    def post(self, request, product_id):
        product = get_object_or_404(Product, pk=product_id)
        _require_company_perm(request.user, product.company_id, "catalog.manage", request=request)
        payload = {**request.data, "product": str(product.id)}
        serializer = ProductVariantSerializer(data=payload)
        serializer.is_valid(raise_exception=True)
        try:
            variant = serializer.save(company=product.company, organization=product.organization)
        except DjangoValidationError as exc:
            _handle_django_validation(exc)
        include_cost = _can_view_cost(request.user, product.organization_id)
        return Response(
            ProductVariantSerializer(variant, context={"include_cost": include_cost}).data,
            status=status.HTTP_201_CREATED,
        )


class BarcodeCreateView(APIView):
    permission_classes = [IsAuthenticated]

    def post(self, request, product_id):
        product = get_object_or_404(Product, pk=product_id)
        _require_company_perm(request.user, product.company_id, "catalog.manage", request=request)
        payload = {**request.data, "product": str(product.id)}
        serializer = BarcodeSerializer(data=payload)
        serializer.is_valid(raise_exception=True)
        try:
            bc = serializer.save(company=product.company, organization=product.organization)
        except DjangoValidationError as exc:
            _handle_django_validation(exc)
        return Response(BarcodeSerializer(bc).data, status=status.HTTP_201_CREATED)


class ProductImageCreateView(APIView):
    permission_classes = [IsAuthenticated]

    def post(self, request, product_id):
        product = get_object_or_404(Product, pk=product_id)
        _require_company_perm(request.user, product.company_id, "catalog.manage", request=request)
        payload = {**request.data, "product": str(product.id)}
        serializer = ProductImageSerializer(data=payload)
        serializer.is_valid(raise_exception=True)
        try:
            img = serializer.save(company=product.company, organization=product.organization)
        except DjangoValidationError as exc:
            _handle_django_validation(exc)
        return Response(ProductImageSerializer(img).data, status=status.HTTP_201_CREATED)


class AttributeValueUpsertView(APIView):
    permission_classes = [IsAuthenticated]

    def post(self, request, product_id):
        product = get_object_or_404(Product, pk=product_id)
        _require_company_perm(request.user, product.company_id, "catalog.manage", request=request)
        payload = {**request.data, "product": str(product.id)}
        serializer = AttributeValueSerializer(data=payload)
        serializer.is_valid(raise_exception=True)
        attr = serializer.validated_data["attribute"]
        variant = serializer.validated_data.get("variant")
        try:
            obj, _ = AttributeValue.objects.update_or_create(
                product=product,
                variant=variant,
                attribute=attr,
                defaults={
                    "organization": product.organization,
                    "company": product.company,
                    "value_text": serializer.validated_data.get("value_text", ""),
                    "value_decimal": serializer.validated_data.get("value_decimal"),
                    "value_boolean": serializer.validated_data.get("value_boolean"),
                    "value_date": serializer.validated_data.get("value_date"),
                    "value_option": serializer.validated_data.get("value_option", ""),
                },
            )
        except DjangoValidationError as exc:
            _handle_django_validation(exc)
        return Response(AttributeValueSerializer(obj).data, status=status.HTTP_201_CREATED)


class ProductTypesView(APIView):
    permission_classes = [IsAuthenticated]

    def get(self, request):
        return Response([{"code": code, "label": label} for code, label in ProductType.choices])


class VariantSearchView(APIView):
    """Paginated variant search for pickers (name, variant name, SKU, barcode) without N+1 requests."""

    permission_classes = [IsAuthenticated]

    def get(self, request):
        company_id = request.query_params.get("company_id", "").strip()
        if company_id:
            comp = _require_company_perm(request.user, company_id, "catalog.view", request=request)
            comp_ids = [comp.id]
        else:
            comp_ids = [
                c.id
                for c in get_accessible_companies(request.user)
                if user_has_permission(request.user, "catalog.view", organization_id=c.organization_id)
            ]
        qs = (
            ProductVariant.objects.filter(
                company_id__in=comp_ids,
                is_archived=False,
                is_active=True,
                product__is_archived=False,
            )
            .select_related("product", "product__base_uom")
            .order_by("product__name", "sku")
        )
        search = request.query_params.get("search", "").strip()
        if search:
            bc_sub = Barcode.objects.filter(
                product_id=OuterRef("product_id"),
                code__icontains=search,
            ).filter(Q(variant_id=OuterRef("id")) | Q(variant_id__isnull=True))
            qs = qs.filter(
                Q(sku__icontains=search)
                | Q(name__icontains=search)
                | Q(product__name__icontains=search)
                | Q(product__sku__icontains=search)
                | Exists(bc_sub)
            )
        paginator = StandardPagination()
        page = paginator.paginate_queryset(qs, request)
        prod_ids = {v.product_id for v in page}
        var_ids = {v.id for v in page}
        barcodes = list(
            Barcode.objects.filter(is_active=True, product_id__in=prod_ids)
            .filter(Q(variant_id__in=var_ids) | Q(variant_id__isnull=True))
            .order_by("-is_primary", "code")
            .values_list("product_id", "variant_id", "code")
        )
        results = []
        for v in page:
            codes: list[str] = []
            for pid, vid, code in barcodes:
                if pid == v.product_id and (vid is None or vid == v.id) and code not in codes:
                    codes.append(code)
            results.append(
                {
                    "id": str(v.id),
                    "product": str(v.product_id),
                    "product_name": v.product.name,
                    "product_sku": v.product.sku,
                    "variant_name": v.name,
                    "sku": v.sku,
                    "barcodes": codes,
                    "uom_symbol": v.product.base_uom.symbol,
                    "track_inventory": v.product.track_inventory,
                }
            )
        return paginator.get_paginated_response(results)
