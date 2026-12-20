from django.contrib import admin

from .models import Membership, Permission, Role

admin.site.register(Permission)
admin.site.register(Role)
admin.site.register(Membership)
