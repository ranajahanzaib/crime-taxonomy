"""Atomically load validated normalized snapshots into PostgreSQL."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import sys
import uuid
from collections import defaultdict
from dataclasses import dataclass
from datetime import UTC, datetime
from pathlib import Path
from typing import Any, Literal

import psycopg
from psycopg.types.json import Jsonb
from pydantic import BaseModel, ValidationError

from validate_sources import IUCR, NIBRS, Metrics, MissingObservation, Observation

ROOT = Path(__file__).resolve().parents[1]
IMPORTER_VERSION = "1"


class MappingReview(BaseModel):
    source_system_id: str
    source_code: str
    target_system_id: str
    target_code: str
    relationship_type: Literal[
        "exact_match",
        "close_match",
        "related_match",
        "observed_mapping",
        "possible_mapping",
    ]
    decision: Literal["accepted", "rejected", "needs_review"]
    reviewer: str
    rationale: str
    created_at: datetime


@dataclass(frozen=True)
class QuarantineRecord:
    source_file: str
    record_number: int
    raw_record: Any
    error: str


@dataclass(frozen=True)
class Snapshot:
    key: str
    source_id: str
    system_id: str
    release_id: str
    release_label: str
    source_url: str
    file_path: str
    sha256: str
    byte_count: int


@dataclass
class ImportBundle:
    manifest: dict[str, Any]
    catalog: list[dict[str, Any]]
    observations: list[dict[str, Any]]
    nibrs: list[dict[str, Any]]
    metrics: list[dict[str, Any]]
    missing: list[dict[str, Any]]
    reviews: list[dict[str, Any]]
    snapshots: list[Snapshot]
    quarantine: list[QuarantineRecord]
    run_manifest: dict[str, Any]
    run_key: str


def canonical_hash(value: Any) -> str:
    encoded = json.dumps(
        value, ensure_ascii=False, sort_keys=True, separators=(",", ":")
    ).encode()
    return hashlib.sha256(encoded).hexdigest()


def file_hash(path: Path) -> tuple[str, int]:
    digest = hashlib.sha256()
    size = 0
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
            size += len(chunk)
    return digest.hexdigest(), size


def load_json(path: Path) -> Any:
    return json.loads(path.read_text(encoding="utf-8"))


def validate_array(
    root: Path,
    filename: str,
    model: type[BaseModel],
    quarantine: list[QuarantineRecord],
) -> list[dict[str, Any]]:
    relative_path = Path(filename)
    path = (
        root / relative_path
        if relative_path.parts and relative_path.parts[0] == "data"
        else root / "data/normalized" / relative_path
    )
    try:
        rows = load_json(path)
    except (OSError, json.JSONDecodeError) as error:
        quarantine.append(
            QuarantineRecord(
                str(path.relative_to(root)), 0, {"parse_error": str(error)}, str(error)
            )
        )
        return []
    if not isinstance(rows, list):
        quarantine.append(
            QuarantineRecord(
                str(path.relative_to(root)),
                0,
                rows,
                "expected a JSON array of records",
            )
        )
        return []
    valid: list[dict[str, Any]] = []
    for index, row in enumerate(rows):
        try:
            model.model_validate(row)
            if not isinstance(row, dict):
                raise TypeError("record must be a JSON object")
            valid.append(row)
        except (ValidationError, TypeError) as error:
            quarantine.append(
                QuarantineRecord(str(path.relative_to(root)), index, row, str(error))
            )
    return valid


def _snapshot(
    root: Path,
    manifest: dict[str, Any],
    key: str,
    source_id: str,
    system_id: str,
    release_id: str,
    release_label: str,
) -> Snapshot:
    entry = manifest["sources"][key]
    snapshot = entry.get("catalog_snapshot") or entry.get("source_snapshot")
    if not isinstance(snapshot, dict):
        raise TypeError(f"manifest source {key} has no source snapshot")
    relative_path = snapshot.get("file")
    source_path = (root / str(relative_path)).resolve()
    if not source_path.is_relative_to(root.resolve()):
        raise ValueError(f"manifest source {key} path escapes the repository")
    actual_sha, actual_bytes = file_hash(source_path)
    if actual_sha != snapshot.get("sha256"):
        raise ValueError(f"manifest checksum does not match {relative_path}")
    if actual_bytes != snapshot.get("bytes"):
        raise ValueError(f"manifest byte count does not match {relative_path}")
    source_url = snapshot.get("source_url")
    if not isinstance(source_url, str) or not source_url.startswith("https://"):
        raise ValueError(f"manifest source {key} has an invalid source URL")
    return Snapshot(
        key=key,
        source_id=source_id,
        system_id=system_id,
        release_id=release_id,
        release_label=release_label,
        source_url=source_url,
        file_path=str(relative_path),
        sha256=actual_sha,
        byte_count=actual_bytes,
    )


def prepare_import(root: Path = ROOT) -> ImportBundle:
    manifest_path = root / "data/manifests/latest.json"
    manifest = load_json(manifest_path)
    if not isinstance(manifest, dict) or not isinstance(manifest.get("sources"), dict):
        raise TypeError("data/manifests/latest.json must contain a sources object")
    retrieved_at = manifest.get("retrieved_at")
    if not isinstance(retrieved_at, str):
        raise TypeError("source manifest is missing retrieved_at")

    quarantine: list[QuarantineRecord] = []
    catalog = validate_array(root, "iucr.json", IUCR, quarantine)
    observations = validate_array(root, "observations.json", Observation, quarantine)
    nibrs = validate_array(root, "nibrs.json", NIBRS, quarantine)
    metrics = validate_array(root, "association_metrics.json", Metrics, quarantine)
    missing = validate_array(
        root, "missing_observations.json", MissingObservation, quarantine
    )
    reviews_path = root / "data/curated/mapping_reviews.json"
    if reviews_path.exists():
        reviews = validate_array(
            root, "data/curated/mapping_reviews.json", MappingReview, quarantine
        )
    else:
        reviews = []

    for filename, rows, code_field in (
        ("iucr.json", catalog, "iucr"),
        ("nibrs.json", nibrs, "code"),
    ):
        seen: set[str] = set()
        for index, row in enumerate(rows):
            code = row[code_field]
            if code in seen:
                quarantine.append(
                    QuarantineRecord(
                        f"data/normalized/{filename}",
                        index,
                        row,
                        f"duplicate classification code {code!r}",
                    )
                )
            seen.add(code)
    for filename, rows, fields in (
        ("observations.json", observations, ("iucr", "fbi_code", "year")),
        ("association_metrics.json", metrics, ("iucr",)),
        ("missing_observations.json", missing, ("iucr",)),
    ):
        seen: set[tuple[Any, ...]] = set()
        for index, row in enumerate(rows):
            key = tuple(row[field] for field in fields)
            if key in seen:
                quarantine.append(
                    QuarantineRecord(
                        f"data/normalized/{filename}",
                        index,
                        row,
                        f"duplicate record key {key!r}",
                    )
                )
            seen.add(key)
    catalog_codes = {row["iucr"] for row in catalog}
    metric_codes = {row["iucr"] for row in metrics}
    if metric_codes != catalog_codes:
        quarantine.append(
            QuarantineRecord(
                "data/normalized/association_metrics.json",
                0,
                {
                    "catalog_codes": sorted(catalog_codes),
                    "metric_codes": sorted(metric_codes),
                },
                "IUCR catalog and association metrics contain different codes",
            )
        )

    try:
        catalog_snapshot = manifest["sources"]["chicago_iucr_catalog"][
            "catalog_snapshot"
        ]
        observations_snapshot = manifest["sources"]["chicago_crime_observations"][
            "source_snapshot"
        ]
        catalog_release_id = f"chicago-iucr:{catalog_snapshot['sha256'][:16]}"
        observations_release_id = (
            f"chicago-fbi-field:{observations_snapshot['sha256'][:16]}"
        )
        snapshot_rows = [
            _snapshot(
                root,
                manifest,
                "chicago_iucr_catalog",
                "chicago-iucr-catalog",
                "chicago-iucr",
                catalog_release_id,
                f"snapshot {retrieved_at} {catalog_snapshot['sha256'][:12]}",
            ),
            _snapshot(
                root,
                manifest,
                "chicago_crime_observations",
                "chicago-crime-data",
                "chicago-fbi-field",
                observations_release_id,
                f"snapshot {retrieved_at} {observations_snapshot['sha256'][:12]}",
            ),
            _snapshot(
                root,
                manifest,
                "chicago_iucr_totals",
                "chicago-crime-data",
                "chicago-fbi-field",
                observations_release_id,
                f"snapshot {retrieved_at} {observations_snapshot['sha256'][:12]}",
            ),
            _snapshot(
                root,
                manifest,
                "fbi_nibrs",
                "fbi-nibrs-docs",
                "fbi-nibrs",
                "fbi-nibrs:2025.0",
                "2025.0",
            ),
        ]
    except (KeyError, TypeError, ValueError, OSError) as error:
        quarantine.append(
            QuarantineRecord("data/manifests/latest.json", 0, manifest, str(error))
        )
        snapshot_rows = []

    input_paths = [
        root / "data/manifests/latest.json",
        *(
            root / "data/normalized" / name
            for name in (
                "iucr.json",
                "observations.json",
                "nibrs.json",
                "association_metrics.json",
                "missing_observations.json",
            )
        ),
    ]
    if reviews_path.exists():
        input_paths.append(reviews_path)
    fingerprints = {}
    for path in input_paths:
        if path.exists():
            digest, size = file_hash(path)
            fingerprints[str(path.relative_to(root))] = {
                "sha256": digest,
                "bytes": size,
            }
    for snapshot in snapshot_rows:
        fingerprints[snapshot.file_path] = {
            "sha256": snapshot.sha256,
            "bytes": snapshot.byte_count,
        }
    run_manifest = {
        "importer_version": IMPORTER_VERSION,
        "normalized_schema_version": "1",
        "normalized_schemas": {
            "iucr": IUCR.model_json_schema(),
            "observations": Observation.model_json_schema(),
            "nibrs": NIBRS.model_json_schema(),
            "association_metrics": Metrics.model_json_schema(),
            "missing_observations": MissingObservation.model_json_schema(),
            "mapping_reviews": MappingReview.model_json_schema(),
        },
        "parser_metadata": {
            "normalizer": "ingestion/ingest.py",
            "derived_metrics": "ingestion/derive_metrics.py",
            "database_importer": "ingestion/load_postgres.py",
        },
        "source_manifest": manifest,
        "input_files": fingerprints,
        "record_counts": {
            "catalog": len(catalog),
            "observations": len(observations),
            "nibrs": len(nibrs),
            "reviews": len(reviews),
        },
    }
    return ImportBundle(
        manifest,
        catalog,
        observations,
        nibrs,
        metrics,
        missing,
        reviews,
        snapshot_rows,
        quarantine,
        run_manifest,
        canonical_hash(run_manifest),
    )


def _run_id(
    connection: psycopg.Connection[Any], bundle: ImportBundle, resume_run: int | None
) -> tuple[int, str]:
    with connection.transaction():
        connection.execute(
            "SELECT pg_advisory_xact_lock(hashtextextended(%s, 0))",
            (bundle.run_key,),
        )
        if resume_run is not None:
            row = connection.execute(
                "SELECT id, run_key, status FROM ingestion_runs WHERE id = %s FOR UPDATE",
                (resume_run,),
            ).fetchone()
            if row is None:
                raise ValueError(f"ingestion run {resume_run} does not exist")
            run_id, existing_key, status = row
            if existing_key != bundle.run_key:
                raise ValueError(
                    "resume input files differ from the recorded run; start a new import"
                )
        else:
            connection.execute(
                "INSERT INTO ingestion_runs (started_at, status, source_id, manifest, run_key, stage) "
                "VALUES (%s, 'running', 'normalized-snapshots', %s, %s, 'validating') "
                "ON CONFLICT (run_key) WHERE run_key IS NOT NULL DO NOTHING",
                (datetime.now(UTC), Jsonb(bundle.run_manifest), bundle.run_key),
            )
            row = connection.execute(
                "SELECT id, status FROM ingestion_runs WHERE run_key = %s FOR UPDATE",
                (bundle.run_key,),
            ).fetchone()
            run_id, status = row
        if status != "succeeded":
            connection.execute(
                "UPDATE ingestion_runs SET status='running', started_at=%s, finished_at=NULL, "
                "error=NULL, stage='validating' WHERE id=%s",
                (datetime.now(UTC), run_id),
            )
    return run_id, status


def _record_failure(
    connection: psycopg.Connection[Any],
    run_id: int,
    error: str,
    quarantine: list[QuarantineRecord] | None = None,
) -> None:
    with connection.transaction():
        for item in quarantine or []:
            connection.execute(
                "INSERT INTO ingestion_quarantine (run_id, source_file, record_number, raw_record, error) "
                "VALUES (%s, %s, %s, %s, %s) ON CONFLICT DO NOTHING",
                (
                    run_id,
                    item.source_file,
                    item.record_number,
                    Jsonb(item.raw_record),
                    item.error,
                ),
            )
        connection.execute(
            "UPDATE ingestion_runs SET status='failed', stage='failed', finished_at=%s, error=%s "
            "WHERE id=%s",
            (datetime.now(UTC), error[:8000], run_id),
        )


def _upsert_release(
    connection: psycopg.Connection[Any], snapshot: Snapshot, retrieved_at: str
) -> None:
    connection.execute(
        "INSERT INTO taxonomy_releases (id, system_id, label, source_url, retrieved_at, source_published_at) "
        "VALUES (%s, %s, %s, %s, %s, %s) "
        "ON CONFLICT (id) DO UPDATE SET label=EXCLUDED.label, source_url=EXCLUDED.source_url, "
        "retrieved_at=EXCLUDED.retrieved_at, source_published_at=EXCLUDED.source_published_at",
        (
            snapshot.release_id,
            snapshot.system_id,
            snapshot.release_label,
            snapshot.source_url,
            retrieved_at,
            "2025-06-23" if snapshot.system_id == "fbi-nibrs" else None,
        ),
    )


def _upsert_source_snapshot(
    connection: psycopg.Connection[Any], snapshot: Snapshot, retrieved_at: str
) -> int:
    connection.execute(
        "INSERT INTO source_snapshots (source_id, release_id, source_url, file_path, sha256, byte_count, retrieved_at) "
        "VALUES (%s, %s, %s, %s, %s, %s, %s) ON CONFLICT (release_id, sha256) DO NOTHING",
        (
            snapshot.source_id,
            snapshot.release_id,
            snapshot.source_url,
            snapshot.file_path,
            snapshot.sha256,
            snapshot.byte_count,
            retrieved_at,
        ),
    )
    return connection.execute(
        "SELECT id FROM source_snapshots WHERE release_id=%s AND sha256=%s",
        (snapshot.release_id, snapshot.sha256),
    ).fetchone()[0]


def _upsert_concept(
    connection: psycopg.Connection[Any], system_id: str, concept_id: str, code: str
) -> None:
    connection.execute(
        "INSERT INTO classification_concepts (id, system_id, external_code) VALUES (%s,%s,%s) "
        "ON CONFLICT (id) DO UPDATE SET system_id=EXCLUDED.system_id, external_code=EXCLUDED.external_code",
        (concept_id, system_id, code),
    )


def _upsert_version(
    connection: psycopg.Connection[Any],
    concept_id: str,
    release_id: str,
    label: str,
    description: str | None,
    index_code: str | None,
    active: bool | None,
    raw_record: dict[str, Any],
) -> None:
    connection.execute(
        "INSERT INTO classification_versions (concept_id, release_id, label, description, index_code, active, raw_record) "
        "VALUES (%s,%s,%s,%s,%s,%s,%s) "
        "ON CONFLICT (concept_id, release_id) DO UPDATE SET label=EXCLUDED.label, "
        "description=EXCLUDED.description, index_code=EXCLUDED.index_code, active=EXCLUDED.active, "
        "raw_record=EXCLUDED.raw_record",
        (
            concept_id,
            release_id,
            label,
            description,
            index_code,
            active,
            Jsonb(raw_record),
        ),
    )


def _track_changes(
    connection: psycopg.Connection[Any],
    system_id: str,
    release_id: str,
    retrieved_at: str,
) -> None:
    previous = connection.execute(
        "SELECT id FROM taxonomy_releases WHERE system_id=%s AND id<>%s AND retrieved_at<%s "
        "ORDER BY retrieved_at DESC, id DESC LIMIT 1",
        (system_id, release_id, retrieved_at),
    ).fetchone()
    if previous is None:
        return
    previous_id = previous[0]
    before = {
        row[0]: {
            "label": row[1],
            "description": row[2],
            "active": row[3],
            "index_code": row[4],
        }
        for row in connection.execute(
            "SELECT concept_id, label, description, active, index_code FROM classification_versions WHERE release_id=%s",
            (previous_id,),
        ).fetchall()
    }
    after = {
        row[0]: {
            "label": row[1],
            "description": row[2],
            "active": row[3],
            "index_code": row[4],
        }
        for row in connection.execute(
            "SELECT concept_id, label, description, active, index_code FROM classification_versions WHERE release_id=%s",
            (release_id,),
        ).fetchall()
    }
    changes: list[tuple[str, str, Any, Any]] = []
    for concept_id in sorted(before.keys() | after.keys()):
        old, new = before.get(concept_id), after.get(concept_id)
        if old is None:
            changes.append((concept_id, "added", None, new))
        elif new is None:
            changes.append((concept_id, "removed", old, None))
        else:
            for field, kind in (
                ("label", "label_changed"),
                ("active", "status_changed"),
                ("description", "definition_changed"),
            ):
                if old[field] != new[field]:
                    changes.append(
                        (concept_id, kind, {field: old[field]}, {field: new[field]})
                    )
    for concept_id, change_type, old, new in changes:
        import_key = canonical_hash(
            [system_id, previous_id, release_id, concept_id, change_type, old, new]
        )
        connection.execute(
            "INSERT INTO taxonomy_changes (system_id, from_release_id, to_release_id, concept_id, change_type, before_value, after_value, import_key) "
            "VALUES (%s,%s,%s,%s,%s,%s,%s,%s) ON CONFLICT DO NOTHING",
            (
                system_id,
                previous_id,
                release_id,
                concept_id,
                change_type,
                Jsonb(old) if old is not None else None,
                Jsonb(new) if new is not None else None,
                import_key,
            ),
        )


def _import_bundle(
    connection: psycopg.Connection[Any], bundle: ImportBundle
) -> dict[str, int]:
    retrieved_at = bundle.manifest["retrieved_at"]
    for snapshot in bundle.snapshots:
        _upsert_release(connection, snapshot, retrieved_at)
    snapshot_ids = {
        item.key: _upsert_source_snapshot(connection, item, retrieved_at)
        for item in bundle.snapshots
    }
    connection.execute(
        "UPDATE ingestion_runs SET stage='source_snapshots', checkpoint=%s WHERE run_key=%s",
        (Jsonb({"snapshots": len(snapshot_ids)}), bundle.run_key),
    )

    iucr_ids: dict[str, str] = {}
    fbi_ids: dict[str, str] = {}
    category_ids: dict[str, str] = {}
    catalog_release = next(
        item.release_id
        for item in bundle.snapshots
        if item.key == "chicago_iucr_catalog"
    )
    observations_release = next(
        item.release_id
        for item in bundle.snapshots
        if item.key == "chicago_crime_observations"
    )
    nibrs_release = next(
        item.release_id for item in bundle.snapshots if item.key == "fbi_nibrs"
    )
    catalog_by_code = {row["iucr"]: row for row in bundle.catalog}
    observed_iucr = {row["iucr"] for row in bundle.observations}
    imported_fbi_codes: set[str] = set()
    for row in bundle.catalog:
        code = row["iucr"]
        concept_id = f"chicago-iucr:{code}"
        iucr_ids[code] = concept_id
        _upsert_concept(connection, "chicago-iucr", concept_id, code)
        _upsert_version(
            connection,
            concept_id,
            catalog_release,
            f"{row['primary_description']} · {row['secondary_description']}",
            row["secondary_description"],
            row["index_code"],
            row["active"],
            row,
        )
        parent = row["primary_description"]
        parent_id = category_ids.setdefault(
            parent,
            f"chicago-iucr:category:{uuid.uuid5(uuid.NAMESPACE_URL, parent)}",
        )
        _upsert_concept(connection, "chicago-iucr", parent_id, parent)
        _upsert_version(
            connection,
            parent_id,
            catalog_release,
            parent,
            None,
            None,
            None,
            {"primary_description": parent, "record_kind": "catalog_category"},
        )
        connection.execute(
            "INSERT INTO classification_relationships (release_id, source_concept_id, target_concept_id, relationship_type, source_snapshot_id) "
            "VALUES (%s,%s,%s,'belongs_to',%s) ON CONFLICT DO NOTHING",
            (
                catalog_release,
                concept_id,
                parent_id,
                snapshot_ids["chicago_iucr_catalog"],
            ),
        )
    for code in sorted(observed_iucr - catalog_by_code.keys()):
        concept_id = f"chicago-iucr:{code}"
        iucr_ids[code] = concept_id
        _upsert_concept(connection, "chicago-iucr", concept_id, code)
        _upsert_version(
            connection,
            concept_id,
            catalog_release,
            code,
            None,
            None,
            None,
            {"code": code, "record_kind": "historical_observation_only"},
        )
    pair_year_counts: dict[tuple[str, str], dict[int, int]] = defaultdict(dict)
    for row in bundle.observations:
        iucr_code, fbi_code = row["iucr"], row["fbi_code"]
        iucr_id = iucr_ids[iucr_code]
        fbi_id = fbi_ids.setdefault(fbi_code, f"chicago-fbi-field:{fbi_code}")
        if fbi_code not in imported_fbi_codes:
            imported_fbi_codes.add(fbi_code)
            _upsert_concept(connection, "chicago-fbi-field", fbi_id, fbi_code)
            _upsert_version(
                connection,
                fbi_id,
                observations_release,
                fbi_code,
                None,
                None,
                None,
                {"code": fbi_code, "namespace_note": "Chicago-published FBI field"},
            )
        connection.execute(
            "INSERT INTO classification_observations (iucr_concept_id, chicago_fbi_concept_id, year, record_count, source_snapshot_id) "
            "VALUES (%s,%s,%s,%s,%s) ON CONFLICT (iucr_concept_id, chicago_fbi_concept_id, year, source_snapshot_id) "
            "DO UPDATE SET record_count=EXCLUDED.record_count",
            (
                iucr_id,
                fbi_id,
                row["year"],
                row["records"],
                snapshot_ids["chicago_crime_observations"],
            ),
        )
        pair_year_counts[(iucr_id, fbi_id)][row["year"]] = row["records"]

    for (iucr_id, fbi_id), years in pair_year_counts.items():
        connection.execute(
            "INSERT INTO crosswalk_mappings (source_concept_id, target_concept_id, relationship_type, lifecycle) "
            "VALUES (%s,%s,'observed_mapping','candidate') ON CONFLICT (source_concept_id, target_concept_id, relationship_type) DO NOTHING",
            (iucr_id, fbi_id),
        )
        mapping_id = connection.execute(
            "SELECT id FROM crosswalk_mappings WHERE source_concept_id=%s AND target_concept_id=%s AND relationship_type='observed_mapping'",
            (iucr_id, fbi_id),
        ).fetchone()[0]
        count = sum(years.values())
        evidence = {
            "semantics": "Observed co-occurrence; this does not establish semantic equivalence.",
            "records_by_year": {
                str(year): records for year, records in sorted(years.items())
            },
        }
        import_key = canonical_hash(
            [mapping_id, snapshot_ids["chicago_crime_observations"], evidence]
        )
        connection.execute(
            "INSERT INTO mapping_evidence (mapping_id, evidence_type, source_snapshot_id, observation_count, evidence, retrieved_at, import_key) "
            "VALUES (%s,'observed_records',%s,%s,%s,%s,%s) ON CONFLICT DO NOTHING",
            (
                mapping_id,
                snapshot_ids["chicago_crime_observations"],
                count,
                Jsonb(evidence),
                retrieved_at,
                import_key,
            ),
        )

    for row in bundle.nibrs:
        concept_id = f"fbi-nibrs:{row['code']}"
        _upsert_concept(connection, "fbi-nibrs", concept_id, row["code"])
        _upsert_version(
            connection,
            concept_id,
            nibrs_release,
            row["name"],
            row.get("definition"),
            None,
            None,
            row,
        )

    for review in bundle.reviews:
        source_id = f"{review['source_system_id']}:{review['source_code']}"
        target_id = f"{review['target_system_id']}:{review['target_code']}"
        mapping = connection.execute(
            "SELECT id FROM crosswalk_mappings WHERE source_concept_id=%s AND target_concept_id=%s AND relationship_type=%s",
            (source_id, target_id, review["relationship_type"]),
        ).fetchone()
        if mapping is None:
            raise ValueError(
                f"curated review refers to missing mapping {source_id} -> {target_id}"
            )
        import_key = canonical_hash(review)
        connection.execute(
            "INSERT INTO mapping_reviews (mapping_id, decision, reviewer, rationale, created_at, import_key) "
            "VALUES (%s,%s,%s,%s,%s,%s) ON CONFLICT DO NOTHING",
            (
                mapping[0],
                review["decision"],
                review["reviewer"],
                review["rationale"],
                review["created_at"],
                import_key,
            ),
        )

    _track_changes(connection, "chicago-iucr", catalog_release, retrieved_at)
    _track_changes(connection, "chicago-fbi-field", observations_release, retrieved_at)
    _track_changes(connection, "fbi-nibrs", nibrs_release, retrieved_at)
    counts = {
        "catalog": len(bundle.catalog),
        "observations": len(bundle.observations),
        "nibrs": len(bundle.nibrs),
        "observed_mappings": len(pair_year_counts),
        "reviews": len(bundle.reviews),
    }
    connection.execute(
        "UPDATE ingestion_runs SET status='succeeded', stage='published', finished_at=%s, error=NULL, checkpoint=%s WHERE run_key=%s",
        (datetime.now(UTC), Jsonb(counts), bundle.run_key),
    )
    return counts


def import_to_postgres(
    database_url: str,
    root: Path = ROOT,
    resume_run: int | None = None,
) -> dict[str, Any]:
    bundle = prepare_import(root)
    # Commit run state independently so a failed publication can be recorded.
    with psycopg.connect(database_url, autocommit=True) as connection:
        run_id, status = _run_id(connection, bundle, resume_run)
        if status == "succeeded":
            return {"run_id": run_id, "status": "succeeded", "reused": True}
        if bundle.quarantine:
            message = (
                f"validation failed with {len(bundle.quarantine)} quarantined record(s)"
            )
            _record_failure(connection, run_id, message, bundle.quarantine)
            return {
                "run_id": run_id,
                "status": "failed",
                "quarantined_records": len(bundle.quarantine),
                "error": message,
            }
        try:
            with connection.transaction():
                counts = _import_bundle(connection, bundle)
        except Exception as error:
            _record_failure(connection, run_id, str(error))
            raise
    return {"run_id": run_id, "status": "succeeded", "counts": counts}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--database-url", default=None, help="PostgreSQL URL (defaults to DATABASE_URL)"
    )
    parser.add_argument(
        "--resume-run", type=int, help="retry an interrupted or failed import run"
    )
    args = parser.parse_args()
    database_url = args.database_url or os.environ.get("DATABASE_URL")
    if not database_url:
        parser.error("set DATABASE_URL or pass --database-url")
    try:
        result = import_to_postgres(database_url, resume_run=args.resume_run)
    except (
        OSError,
        ValueError,
        TypeError,
        KeyError,
        json.JSONDecodeError,
        psycopg.Error,
    ) as error:
        print(
            json.dumps({"status": "failed", "error": str(error)}, indent=2),
            file=sys.stderr,
        )
        return 1
    print(json.dumps(result, indent=2))
    return 1 if result["status"] == "failed" else 0


if __name__ == "__main__":
    raise SystemExit(main())
