export PATH := $(CURDIR)/bin:$(HOME)/.cargo/bin:$(PATH)
export DEVELOPER_DIR ?= /Library/Developer/CommandLineTools
export SDKROOT ?= /Library/Developer/CommandLineTools/SDKs/MacOSX.sdk

PNPM ?= $(CURDIR)/bin/pnpm
CI_DATABASE_URL ?= $(if $(DATABASE_URL),$(DATABASE_URL),postgres://crime_taxonomy:local_development_only@localhost:5432/crime_taxonomy)

.PHONY: setup dev db-up db-migrate db-import ingest refresh derive-analysis validate validate-sources build test lint format format-check export clean ci ci-python ci-rust ci-web ci-browser ci-database check-api-types typecheck

setup:
	cd ingestion && uv sync --locked
	$(PNPM) install --frozen-lockfile

db-up:
	docker compose up -d --wait db

db-migrate:
	set -a; . ./.env; set +a; sh database/migrate.sh

db-import:
	cd ingestion && uv run --locked python validate_sources.py
	cd ingestion && uv run --locked python load_postgres.py

ingest:
	cd ingestion && uv run --locked python ingest.py
	cp data/normalized/iucr.json apps/web/public/data/iucr.json
	cp data/normalized/observations.json apps/web/public/data/observations.json
	cp data/normalized/missing_observations.json apps/web/public/data/missing_observations.json
	cp data/normalized/association_metrics.json apps/web/public/data/association_metrics.json
	cp data/normalized/nibrs.json apps/web/public/data/nibrs.json
	cp data/manifests/latest.json apps/web/public/data/manifest.json

refresh: ingest

derive-analysis:
	cd ingestion && uv run --locked python derive_metrics.py

ingest-docker:
	docker compose --profile tools run --rm ingest

validate:
	cd ingestion && uv run --locked python -m unittest discover -s tests -v

validate-sources:
	cd ingestion && uv run --locked python validate_sources.py

dev:
	docker compose up --build

build:
	cargo build --workspace --release
	$(PNPM) --filter @crime-taxonomy/web build

test:
	cargo test --workspace
	$(MAKE) validate

lint:
	cd ingestion && uv run --locked ruff check
	cargo clippy --workspace --all-targets -- -D warnings
	$(PNPM) --filter @crime-taxonomy/web lint

format:
	cargo fmt --all
	cd ingestion && uv run --locked ruff format
	$(PNPM) --filter @crime-taxonomy/web exec prettier --write .

format-check:
	cargo fmt --all -- --check
	cd ingestion && uv run --locked ruff format --check
	$(PNPM) --filter @crime-taxonomy/web format:check

export:
	python3 scripts/export_csv.py

clean:
	rm -rf apps/web/.next target

# Run the same validation commands as the GitHub Actions jobs.
ci:
	$(MAKE) db-up
	$(MAKE) ci-python
	$(MAKE) ci-rust
	$(MAKE) ci-web
	$(MAKE) ci-browser
	$(MAKE) ci-database

ci-python:
	cd ingestion && uv sync --locked
	cd ingestion && uv run --locked python -m unittest discover -s tests -v
	cd ingestion && uv run --locked python validate_sources.py
	cd ingestion && uv run --locked ruff check
	cd ingestion && uv run --locked ruff format --check

ci-rust:
	cargo fmt --all -- --check
	cargo clippy --workspace --all-targets -- -D warnings
	cargo test --workspace

ci-web:
	$(PNPM) --filter @crime-taxonomy/web generate:api-types
	git diff --exit-code -- apps/web/lib/api-types.generated.ts
	$(PNPM) --filter @crime-taxonomy/web typecheck
	$(PNPM) --filter @crime-taxonomy/web lint
	$(PNPM) --filter @crime-taxonomy/web format:check
	$(PNPM) --filter @crime-taxonomy/web build

check-api-types:
	$(PNPM) --filter @crime-taxonomy/web generate:api-types
	git diff --exit-code -- apps/web/lib/api-types.generated.ts

typecheck:
	$(PNPM) --filter @crime-taxonomy/web typecheck

ci-browser:
	$(PNPM) --filter @crime-taxonomy/web build
	@if [ "$$(uname -s)" = "Linux" ]; then \
		$(PNPM) --filter @crime-taxonomy/web exec playwright install --with-deps chromium; \
	else \
		$(PNPM) --filter @crime-taxonomy/web exec playwright install chromium; \
	fi
	$(PNPM) --filter @crime-taxonomy/web test:e2e
	$(PNPM) --filter @crime-taxonomy/web benchmark

ci-database:
	DATABASE_URL="$(CI_DATABASE_URL)" sh database/verify-migrations.sh
	cd ingestion && uv sync --locked
	cd ingestion && DATABASE_URL="$(CI_DATABASE_URL)" uv run --locked python -m unittest discover -s tests -p 'test_load_postgres.py' -v
	DATABASE_URL="$(CI_DATABASE_URL)" cargo test -p taxonomy-api -- --ignored --test-threads=1
