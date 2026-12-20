"""Root URL configuration for Mise Core API."""

from django.contrib import admin
from django.urls import include, path
from drf_spectacular.views import SpectacularAPIView, SpectacularRedocView, SpectacularSwaggerView

from apps.common.views import HealthCheckView
from apps.rbac.views import (
    AdminSettingsView,
    DashboardSummaryView,
    FinanceMetricsView,
)

urlpatterns = [
    path("django-admin/", admin.site.urls),
    path("api/v1/health/", HealthCheckView.as_view(), name="health-check"),
    path("api/v1/auth/", include("apps.accounts.urls")),
    path("api/v1/tenancy/", include("apps.tenancy.urls")),
    path("api/v1/profiles/", include("apps.profiles.urls")),
    path("api/v1/rbac/", include("apps.rbac.urls")),
    path("api/v1/audit/", include("apps.audit.urls")),
    path("api/v1/catalog/", include("apps.catalog.urls")),
    path("api/v1/inventory/", include("apps.inventory.urls")),
    path("api/v1/purchasing/", include("apps.purchasing.urls")),
    path("api/v1/dashboard/summary/", DashboardSummaryView.as_view(), name="dashboard-summary"),
    path("api/v1/finance/metrics/", FinanceMetricsView.as_view(), name="finance-metrics"),
    path("api/v1/admin/settings/", AdminSettingsView.as_view(), name="admin-settings"),
    # OpenAPI schema & interactive documentation
    path("api/schema/", SpectacularAPIView.as_view(), name="schema"),
    path("api/docs/", SpectacularSwaggerView.as_view(url_name="schema"), name="swagger-ui"),
    path("api/redoc/", SpectacularRedocView.as_view(url_name="schema"), name="redoc"),
]
