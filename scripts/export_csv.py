"""Export normalized research snapshots as provenance-linked CSV and JSON files."""
from __future__ import annotations

import csv
import json
import os
import tempfile
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[1]
NORMALIZED = ROOT / "data/normalized"
SOURCE_MANIFEST = ROOT / "data/manifests/latest.json"
OUTPUT = ROOT / "data/exports"

CATALOG_COLUMNS = (
    "iucr",
    "primary_description",
    "secondary_description",
    "index_code",
    "active",
)
OBSERVATION_COLUMNS = ("iucr", "fbi_code", "year", "records")
MISSING_OBSERVATION_COLUMNS = ("iucr", "records")
METRIC_COLUMNS = (
    "iucr",
    "observed_records_with_fbi_code",
    "records_missing_fbi_code",
    "total_records_with_iucr",
    "usable_fbi_code_coverage",
    "distinct_fbi_codes",
    "most_frequent_fbi_code",
    "most_frequent_code_records",
    "most_frequent_code_share",
    "mapping_entropy_bits",
    "first_observed_year",
    "last_observed_year",
    "dominant_code_year_stability",
    "years_with_usable_code",
)
NIBRS_REQUIRED_COLUMNS = (
    "namespace",
    "release",
    "code",
    "name",
    "group",
    "category",
    "crime_against",
    "federal_tribal_only",
    "definition",
    "definition_section",
    "official_definition_available",
    "source_url",
)
NIBRS_COLUMNS = (
    *NIBRS_REQUIRED_COLUMNS,
    "converted_to",
    "source_note",
    "status",
)


def read_json(path: Path) -> Any:
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        raise ValueError(f"Cannot read {path.relative_to(ROOT)}: {error}") from error


def read_rows(filename: str, columns: tuple[str, ...]) -> list[dict[str, Any]]:
    path = NORMALIZED / filename
    rows = read_json(path)
    if not isinstance(rows, list):
        raise ValueError(f"{path.relative_to(ROOT)} must contain a JSON array")
    for index, row in enumerate(rows):
        if not isinstance(row, dict):
            raise ValueError(f"{path.relative_to(ROOT)} record {index} must be an object")
        missing = [column for column in columns if column not in row]
        if missing:
            raise ValueError(
                f"{path.relative_to(ROOT)} record {index} is missing fields: {', '.join(missing)}"
            )
    return rows


def collect_checksums(value: Any, prefix: str = "") -> dict[str, str]:
    checksums: dict[str, str] = {}
    if isinstance(value, dict):
        if isinstance(value.get("sha256"), str):
            checksums[prefix or "source"] = value["sha256"]
        for key, child in value.items():
            child_prefix = f"{prefix}.{key}" if prefix else key
            checksums.update(collect_checksums(child, child_prefix))
    elif isinstance(value, list):
        for index, child in enumerate(value):
            checksums.update(collect_checksums(child, f"{prefix}[{index}]"))
    return checksums


def csv_payload(rows: list[dict[str, Any]], columns: tuple[str, ...]) -> str:
    from io import StringIO

    buffer = StringIO(newline="")
    writer = csv.DictWriter(buffer, fieldnames=columns, extrasaction="ignore", lineterminator="\n")
    writer.writeheader()
    writer.writerows(rows)
    return buffer.getvalue()


def write_atomic(path: Path, payload: str) -> None:
    descriptor, temporary_name = tempfile.mkstemp(prefix=f".{path.name}.", dir=path.parent)
    try:
        with os.fdopen(descriptor, "w", encoding="utf-8", newline="") as handle:
            handle.write(payload)
            handle.flush()
            os.fsync(handle.fileno())
        os.replace(temporary_name, path)
    except Exception:
        try:
            os.unlink(temporary_name)
        except FileNotFoundError:
            pass
        raise


def main() -> None:
    catalog = read_rows("iucr.json", CATALOG_COLUMNS)
    observations = read_rows("observations.json", OBSERVATION_COLUMNS)
    missing_observations = read_rows(
        "missing_observations.json", MISSING_OBSERVATION_COLUMNS
    )
    metrics = read_rows("association_metrics.json", METRIC_COLUMNS)
    nibrs = read_rows("nibrs.json", NIBRS_REQUIRED_COLUMNS)
    source_manifest = read_json(SOURCE_MANIFEST)
    if not isinstance(source_manifest, dict) or not isinstance(source_manifest.get("sources"), dict):
        raise ValueError("data/manifests/latest.json must contain a sources object")

    for index, row in enumerate(catalog):
        if not isinstance(row["iucr"], str) or len(row["iucr"]) != 4:
            raise ValueError(f"IUCR catalog record {index} must retain a four-character string code")
    for index, row in enumerate(observations):
        if not isinstance(row["iucr"], str) or not isinstance(row["fbi_code"], str):
            raise ValueError(f"Observation record {index} codes must remain strings")
    for index, row in enumerate(missing_observations):
        if not isinstance(row["iucr"], str):
            raise ValueError(
                f"Missing-code observation record {index} IUCR code must remain a string"
            )
    for index, row in enumerate(metrics):
        if not isinstance(row["iucr"], str):
            raise ValueError(f"Association metric record {index} IUCR code must remain a string")
    for index, row in enumerate(nibrs):
        if not isinstance(row["code"], str):
            raise ValueError(f"NIBRS record {index} offense code must remain a string")

    source_checksums = collect_checksums(source_manifest.get("sources"))
    snapshot = {
        "generated_at": datetime.now(timezone.utc).isoformat(timespec="seconds"),
        "source_manifest_retrieved_at": source_manifest.get("retrieved_at"),
        "source_checksums": source_checksums,
        "source_manifest": source_manifest,
        "relationship_semantics": {
            "observed_associations": (
                "Grouped record co-occurrence; this does not assert semantic equivalence."
            ),
            "missing_fbi_code_observations": (
                "A separate observation denominator; this is not evidence that a "
                "semantic mapping is absent."
            ),
        },
        "datasets": {
            "iucr_catalog": catalog,
            "observed_associations": observations,
            "missing_fbi_code_observations": missing_observations,
            "association_metrics": metrics,
            "nibrs_offenses": nibrs,
        },
    }

    OUTPUT.mkdir(parents=True, exist_ok=True)
    outputs = {
        "iucr_catalog.csv": csv_payload(catalog, CATALOG_COLUMNS),
        "observed_associations.csv": csv_payload(observations, OBSERVATION_COLUMNS),
        "missing_fbi_code_observations.csv": csv_payload(
            missing_observations, MISSING_OBSERVATION_COLUMNS
        ),
        "association_metrics.csv": csv_payload(metrics, METRIC_COLUMNS),
        "nibrs_offenses.csv": csv_payload(nibrs, NIBRS_COLUMNS),
        "taxonomy_snapshot.json": json.dumps(snapshot, indent=2, ensure_ascii=False) + "\n",
    }
    manifest = {
        "generated_at": datetime.now(timezone.utc).isoformat(timespec="seconds"),
        "source_manifest": "data/manifests/latest.json",
        "source_manifest_retrieved_at": source_manifest.get("retrieved_at"),
        "source_checksums": source_checksums,
        "exports": {
            "iucr_catalog.csv": {"records": len(catalog), "fields": list(CATALOG_COLUMNS)},
            "observed_associations.csv": {"records": len(observations), "fields": list(OBSERVATION_COLUMNS)},
            "missing_fbi_code_observations.csv": {
                "records": len(missing_observations),
                "fields": list(MISSING_OBSERVATION_COLUMNS),
                "scope_note": (
                    "Missing Chicago-published FBI-field observations are not evidence "
                    "of a missing semantic crosswalk."
                ),
            },
            "association_metrics.csv": {"records": len(metrics), "fields": list(METRIC_COLUMNS)},
            "nibrs_offenses.csv": {"records": len(nibrs), "fields": list(NIBRS_COLUMNS)},
            "taxonomy_snapshot.json": {
                "datasets": {
                    "iucr_catalog": len(catalog),
                    "observed_associations": len(observations),
                    "missing_fbi_code_observations": len(missing_observations),
                    "association_metrics": len(metrics),
                    "nibrs_offenses": len(nibrs),
                },
                "source_manifest": "data/manifests/latest.json",
            },
        },
    }
    outputs["manifest.json"] = json.dumps(manifest, indent=2, ensure_ascii=False) + "\n"

    for filename, payload in outputs.items():
        write_atomic(OUTPUT / filename, payload)
    print(f"Exported {len(outputs) - 2} CSV files and one JSON bundle to {OUTPUT.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
