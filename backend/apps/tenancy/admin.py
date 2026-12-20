from django.contrib import admin

from .models import Branch, Company, Organization, Warehouse

admin.site.register(Organization)
admin.site.register(Company)
admin.site.register(Branch)
admin.site.register(Warehouse)
