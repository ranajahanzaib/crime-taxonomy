#!/usr/bin/env sh
set -eu

if [ -z "${DATABASE_URL:-}" ]; then
  echo "DATABASE_URL is required" >&2
  exit 2
fi

script_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
sh "$script_dir/migrate.sh"
sh "$script_dir/migrate.sh"

psql "$DATABASE_URL" -v ON_ERROR_STOP=1 <<'SQL'
DO $$
BEGIN
  IF NOT EXISTS (SELECT 1 FROM schema_migrations WHERE version = '0001_foundation') THEN
    RAISE EXCEPTION 'foundation migration was not recorded';
  END IF;
  IF to_regclass('public.classification_systems') IS NULL THEN
    RAISE EXCEPTION 'classification_systems table is missing';
  END IF;
  IF to_regclass('public.classification_observations') IS NULL THEN
    RAISE EXCEPTION 'classification_observations table is missing';
  END IF;
  IF to_regclass('public.classification_versions_search_idx') IS NULL THEN
    RAISE EXCEPTION 'classification search index is missing';
  END IF;
  IF NOT EXISTS (SELECT 1 FROM schema_migrations WHERE version = '0002_transactional_ingestion') THEN
    RAISE EXCEPTION 'transactional ingestion migration was not recorded';
  END IF;
  IF to_regclass('public.ingestion_quarantine') IS NULL THEN
    RAISE EXCEPTION 'ingestion_quarantine table is missing';
  END IF;
  IF to_regclass('public.ingestion_runs_run_key_idx') IS NULL THEN
    RAISE EXCEPTION 'ingestion run idempotency index is missing';
  END IF;
END
$$;
SQL

echo "Database migrations applied, rerun safely, and verified."
