from django.urls import path

from .views import (
    BranchDetailView,
    BranchListView,
    CompanyListView,
    OrganizationListView,
    TenantContextView,
    WarehouseListView,
)

urlpatterns = [
    path("context/", TenantContextView.as_view(), name="tenancy-context"),
    path("organizations/", OrganizationListView.as_view(), name="tenancy-organizations"),
    path("companies/", CompanyListView.as_view(), name="tenancy-companies"),
    path("branches/", BranchListView.as_view(), name="tenancy-branches"),
    path("branches/<str:branch_id>/", BranchDetailView.as_view(), name="tenancy-branch-detail"),
    path("warehouses/", WarehouseListView.as_view(), name="tenancy-warehouses"),
]
