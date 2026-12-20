from django.db import connection
from drf_spectacular.utils import extend_schema
from rest_framework import serializers, status
from rest_framework.permissions import AllowAny
from rest_framework.response import Response
from rest_framework.views import APIView


class HealthResponseSerializer(serializers.Serializer):
    status = serializers.CharField()
    service = serializers.CharField()
    database = serializers.CharField()
    odoo_dependency = serializers.BooleanField()
    version = serializers.CharField()


class HealthCheckView(APIView):
    """Unauthenticated liveness/readiness check verifying database connectivity."""

    permission_classes = [AllowAny]
    authentication_classes = []

    @extend_schema(responses={200: HealthResponseSerializer, 503: HealthResponseSerializer})
    def get(self, request):
        db_status = "ok"
        http_status = status.HTTP_200_OK
        overall = "ok"
        try:
            with connection.cursor() as cursor:
                cursor.execute("SELECT 1")
                cursor.fetchone()
        except Exception:
            db_status = "error"
            overall = "degraded"
            http_status = status.HTTP_503_SERVICE_UNAVAILABLE

        return Response(
            {
                "status": overall,
                "service": "mise-backend",
                "database": db_status,
                "odoo_dependency": False,
                "version": "0.3.0",
            },
            status=http_status,
        )
