#!/usr/bin/env bash
set -euo pipefail

python manage.py migrate --noinput
python manage.py collectstatic --noinput --clear >/dev/null 2>&1 || true

if [ "${MISE_AUTO_SEED:-false}" = "true" ]; then
  python manage.py seed_mise_demo
  python manage.py seed_mise_catalog
fi

exec gunicorn mise_core.wsgi:application \
  --bind 0.0.0.0:8000 \
  --workers "${GUNICORN_WORKERS:-2}" \
  --timeout "${GUNICORN_TIMEOUT:-60}" \
  --access-logfile - \
  --error-logfile -
