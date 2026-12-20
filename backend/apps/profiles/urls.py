from django.urls import path

from .views import (
    BranchProfileView,
    CategoryConfigDetailView,
    CategoryConfigListCreateView,
    TemplateRegistryView,
)

urlpatterns = [
    path("templates/", TemplateRegistryView.as_view(), name="profile-templates"),
    path("branches/<str:branch_id>/", BranchProfileView.as_view(), name="branch-profile"),
    path("categories/", CategoryConfigListCreateView.as_view(), name="category-list-create"),
    path("categories/<str:category_id>/", CategoryConfigDetailView.as_view(), name="category-detail"),
]
