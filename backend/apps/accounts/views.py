from drf_spectacular.utils import extend_schema
from rest_framework import status
from rest_framework.permissions import AllowAny, IsAuthenticated
from rest_framework.response import Response
from rest_framework.views import APIView
from rest_framework_simplejwt.exceptions import TokenError
from rest_framework_simplejwt.tokens import RefreshToken
from rest_framework_simplejwt.views import TokenObtainPairView, TokenRefreshView

from apps.audit.services import record_audit_event
from apps.rbac.services import serialize_user_memberships

from .serializers import (
    ChangePasswordSerializer,
    LogoutSerializer,
    MiseTokenObtainPairSerializer,
    UserSerializer,
    UserUpdateSerializer,
)


class LoginView(TokenObtainPairView):
    permission_classes = [AllowAny]
    serializer_class = MiseTokenObtainPairSerializer

    def post(self, request, *args, **kwargs):
        response = super().post(request, *args, **kwargs)
        if response.status_code == status.HTTP_200_OK:
            user_data = response.data.get("user") or {}
            record_audit_event(
                action="auth.login",
                actor_email=user_data.get("email", ""),
                resource_type="user",
                resource_id=str(user_data.get("id", "")),
                request=request,
            )
        return response


class RefreshView(TokenRefreshView):
    permission_classes = [AllowAny]


class LogoutView(APIView):
    permission_classes = [IsAuthenticated]

    @extend_schema(request=LogoutSerializer, responses={200: dict})
    def post(self, request):
        serializer = LogoutSerializer(data=request.data)
        serializer.is_valid(raise_exception=True)
        try:
            token = RefreshToken(serializer.validated_data["refresh"])
            token.blacklist()
        except TokenError:
            return Response({"detail": "Invalid or expired refresh token."}, status=status.HTTP_400_BAD_REQUEST)

        record_audit_event(
            action="auth.logout",
            actor=request.user,
            resource_type="user",
            resource_id=str(request.user.id),
            request=request,
        )
        return Response({"status": "logged_out"})


class MeView(APIView):
    permission_classes = [IsAuthenticated]

    @extend_schema(responses={200: UserSerializer})
    def get(self, request):
        return Response(
            {
                "user": UserSerializer(request.user).data,
                "memberships": serialize_user_memberships(request.user),
            }
        )

    @extend_schema(request=UserUpdateSerializer, responses={200: UserSerializer})
    def patch(self, request):
        serializer = UserUpdateSerializer(request.user, data=request.data, partial=True)
        serializer.is_valid(raise_exception=True)
        serializer.save()
        record_audit_event(
            action="user.settings_updated",
            actor=request.user,
            resource_type="user",
            resource_id=str(request.user.id),
            metadata={"fields": sorted(serializer.validated_data.keys())},
            request=request,
        )
        return Response(
            {
                "user": UserSerializer(request.user).data,
                "memberships": serialize_user_memberships(request.user),
            }
        )


class ChangePasswordView(APIView):
    permission_classes = [IsAuthenticated]

    @extend_schema(request=ChangePasswordSerializer, responses={200: dict})
    def post(self, request):
        serializer = ChangePasswordSerializer(data=request.data)
        serializer.is_valid(raise_exception=True)
        if not request.user.check_password(serializer.validated_data["current_password"]):
            return Response({"detail": "Current password is incorrect."}, status=status.HTTP_400_BAD_REQUEST)

        request.user.set_password(serializer.validated_data["new_password"])
        request.user.save(update_fields=["password", "updated_at"])
        record_audit_event(
            action="user.password_changed",
            actor=request.user,
            resource_type="user",
            resource_id=str(request.user.id),
            request=request,
        )
        return Response({"status": "password_updated"})
