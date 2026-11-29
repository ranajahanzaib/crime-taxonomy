#!/usr/bin/env sh
set -eu
if [ -z "${DATABASE_URL:-}" ]; then echo "DATABASE_URL is required" >&2; exit 2; fi
for migration in "$(dirname "$0")"/migrations/*.sql; do
  version=$(basename "$migration" .sql)
  table_exists=$(psql "$DATABASE_URL" -tAc "SELECT to_regclass('public.schema_migrations') IS NOT NULL")
  applied=false
  if [ "$table_exists" = "t" ]; then
    applied=$(psql "$DATABASE_URL" -tAc "SELECT EXISTS (SELECT 1 FROM schema_migrations WHERE version='$version')")
  fi
  if [ "$applied" = "t" ]; then continue; fi
  psql "$DATABASE_URL" -1 -v ON_ERROR_STOP=1 -f "$migration"
done
