from django.urls import path

from .views import MembershipListView, RoleListView

urlpatterns = [
    path("roles/", RoleListView.as_view(), name="rbac-roles"),
    path("memberships/", MembershipListView.as_view(), name="rbac-memberships"),
]
