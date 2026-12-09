export PATH := $(CURDIR)/bin:$(HOME)/.cargo/bin:$(PATH)
export DEVELOPER_DIR ?= /Library/Developer/CommandLineTools
export SDKROOT ?= /Library/Developer/CommandLineTools/SDKs/MacOSX.sdk

PNPM ?= $(CURDIR)/bin/pnpm

.PHONY: setup dev db-up db-migrate ingest refresh derive-analysis validate validate-sources build test lint format format-check export clean

setup:
	cd ingestion && uv sync --locked
	$(PNPM) install --frozen-lockfile

db-up:
	docker compose up -d db

db-migrate:
	set -a; . ./.env; set +a; sh database/migrate.sh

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
