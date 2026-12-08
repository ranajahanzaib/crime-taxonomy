"""Fetch and normalize public Chicago taxonomy and aggregate observations."""

from __future__ import annotations

import hashlib
import json
import os
import time
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

import httpx
import polars as pl
from pydantic import BaseModel, ConfigDict, Field
from analysis import build_association_metrics
from nibrs import NIBRS_MANUAL_URL, parse_nibrs_pdf

ROOT = Path(__file__).resolve().parents[1]
RAW = ROOT / "data/raw"
NORMALIZED = ROOT / "data/normalized"
MANIFESTS = ROOT / "data/manifests"
PUBLIC_DATA = ROOT / "apps/web/public/data"
CATALOG_ID = "c7ck-438e"
CRIMES_ID = "ijzp-q8t2"


class IUCRRecord(BaseModel):
    model_config = ConfigDict(extra="allow")
    iucr: str = Field(min_length=1, strict=True)
    primary_description: str
    secondary_description: str
    index_code: str
    active: bool


def get_json(
    client: httpx.Client, url: str, params: dict[str, Any] | None = None
) -> Any:
    for attempt in range(5):
        try:
            response = client.get(url, params=params)
        except httpx.TimeoutException:
            if attempt == 4:
                raise
            time.sleep(min(2**attempt, 20))
            continue
        if response.status_code == 429 or response.status_code >= 500:
            time.sleep(min(2**attempt, 20))
            continue
        response.raise_for_status()
        return response.json()
    response.raise_for_status()
    raise RuntimeError("unreachable")


def write_snapshot(
    name: str, payload: bytes, retrieved: str, source_url: str, extension: str = "json"
) -> dict[str, Any]:
    RAW.mkdir(parents=True, exist_ok=True)
    stamp = retrieved[:19].replace("-", "").replace(":", "")
    path = RAW / f"{name}-{stamp}.{extension}"
    temp = path.with_suffix(f".{extension}.tmp")
    temp.write_bytes(payload)
    temp.replace(path)
    return {
        "file": str(path.relative_to(ROOT)),
        "sha256": hashlib.sha256(payload).hexdigest(),
        "bytes": len(payload),
        "source_url": source_url,
    }


def write_json_atomic(path: Path, value: Any, *, pretty: bool = False) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    payload = (
        json.dumps(
            value,
            ensure_ascii=False,
            indent=2 if pretty else None,
            separators=None if pretty else (",", ":"),
        )
        + "\n"
    )
    temporary = path.with_suffix(path.suffix + ".tmp")
    temporary.write_text(payload)
    temporary.replace(path)


def get_bytes(client: httpx.Client, url: str) -> bytes:
    for attempt in range(5):
        try:
            response = client.get(url)
        except httpx.TimeoutException:
            if attempt == 4:
                raise
            time.sleep(min(2**attempt, 20))
            continue
        if response.status_code == 429 or response.status_code >= 500:
            if attempt == 4:
                response.raise_for_status()
            time.sleep(min(2**attempt, 20))
            continue
        response.raise_for_status()
        return response.content
    raise RuntimeError("unreachable")


def main() -> None:
    retrieved = datetime.now(timezone.utc).isoformat(timespec="seconds")
    headers = {"User-Agent": "CrimeTaxonomy/0.1 (reproducible public-data research)"}
    with httpx.Client(timeout=90, headers=headers) as client:
        metadata_url = f"https://data.cityofchicago.org/api/views/{CATALOG_ID}.json"
        metadata = get_json(client, metadata_url)
        fields = {c["fieldName"] for c in metadata.get("columns", [])}
        expected = {
            "iucr",
            "primary_description",
            "secondary_description",
            "index_code",
            "active",
        }
        if not expected.issubset(fields):
            raise ValueError(
                f"IUCR catalog schema changed: expected {expected}, found {fields}"
            )
        catalog_url = f"https://data.cityofchicago.org/resource/{CATALOG_ID}.json"
        catalog = get_json(client, catalog_url, {"$limit": 5000, "$order": "iucr"})
        validated = [IUCRRecord.model_validate(row).model_dump() for row in catalog]
        # Keep codes as strings through Polars and JSON serialization.
        catalog_df = pl.DataFrame(validated, schema_overrides={"iucr": pl.String})
        catalog_records = catalog_df.sort("iucr").to_dicts()
        catalog_payload = json.dumps(
            catalog, ensure_ascii=False, separators=(",", ":")
        ).encode()
        catalog_snapshot = write_snapshot(
            "iucr-catalog", catalog_payload, retrieved, catalog_url
        )

        observations_url = f"https://data.cityofchicago.org/resource/{CRIMES_ID}.json"
        query = {
            "$select": "iucr,fbi_code,year,count(*) as records",
            "$where": "iucr IS NOT NULL AND fbi_code IS NOT NULL",
            "$group": "iucr,fbi_code,year",
            "$order": "iucr,fbi_code,year",
            "$limit": 50000,
        }
        observations = []
        offset = 0
        while True:
            page = get_json(client, observations_url, {**query, "$offset": offset})
            observations.extend(page)
            if len(page) < 50000:
                break
            offset += len(page)
        obs_df = pl.DataFrame(observations).with_columns(
            pl.col("iucr").cast(pl.String),
            pl.col("fbi_code").cast(pl.String),
            pl.col("year").cast(pl.Int32),
            pl.col("records").cast(pl.UInt64),
        )
        observed_records = obs_df.sort(["iucr", "fbi_code", "year"]).to_dicts()
        observations_payload = json.dumps(
            observations, ensure_ascii=False, separators=(",", ":")
        ).encode()
        observations_snapshot = write_snapshot(
            "chicago-observations", observations_payload, retrieved, observations_url
        )

        total_query = {
            "$select": "iucr,count(*) as records",
            "$where": "iucr IS NOT NULL",
            "$group": "iucr",
            "$order": "iucr,year",
            "$limit": 50000,
        }
        total_observations = []
        offset = 0
        while True:
            page = get_json(
                client, observations_url, {**total_query, "$offset": offset}
            )
            total_observations.extend(page)
            if len(page) < 50000:
                break
            offset += len(page)
        total_df = pl.DataFrame(total_observations).with_columns(
            pl.col("iucr").cast(pl.String),
            pl.col("records").cast(pl.UInt64),
        )
        total_records = total_df.sort(["iucr"]).to_dicts()
        total_payload = json.dumps(
            total_observations, ensure_ascii=False, separators=(",", ":")
        ).encode()
        total_snapshot = write_snapshot(
            "chicago-iucr-year-totals", total_payload, retrieved, observations_url
        )

        nibrs_pdf = get_bytes(client, NIBRS_MANUAL_URL)
        nibrs_records, nibrs_manifest = parse_nibrs_pdf(nibrs_pdf)
        nibrs_snapshot = write_snapshot(
            "fbi-nibrs-user-manual-2025.0",
            nibrs_pdf,
            retrieved,
            NIBRS_MANUAL_URL,
            "pdf",
        )

    write_json_atomic(NORMALIZED / "iucr.json", catalog_records, pretty=True)
    write_json_atomic(NORMALIZED / "observations.json", observed_records)
    write_json_atomic(NORMALIZED / "nibrs.json", nibrs_records, pretty=True)
    total_counts = {record["iucr"]: int(record["records"]) for record in total_records}
    metric_records, missing_records = build_association_metrics(
        catalog_records, observed_records, total_counts
    )
    write_json_atomic(NORMALIZED / "missing_observations.json", missing_records)
    write_json_atomic(NORMALIZED / "association_metrics.json", metric_records)
    manifest = {
        "retrieved_at": retrieved,
        "sources": {
            "chicago_iucr_catalog": {
                "dataset_id": CATALOG_ID,
                "title": metadata.get("name"),
                "catalog_snapshot": catalog_snapshot,
                "records": len(catalog_records),
                "fields": sorted(expected),
                "active_records": sum(r["active"] for r in catalog_records),
            },
            "chicago_crime_observations": {
                "dataset_id": CRIMES_ID,
                "aggregation": "count by IUCR, Chicago-published FBI code, and year",
                "records": len(observed_records),
                "source_snapshot": observations_snapshot,
                "scope_note": "Chicago-published FBI field; not asserted equivalent to FBI UCR/SRS or NIBRS.",
            },
            "chicago_iucr_totals": {
                "dataset_id": CRIMES_ID,
                "aggregation": "count by IUCR across all FBI-field values",
                "groups": len(total_records),
                "source_snapshot": total_snapshot,
            },
            "chicago_missing_fbi_code_observations": {
                "dataset_id": CRIMES_ID,
                "aggregation": "derived all-IUCR count minus valid Chicago FBI-field groups",
                "groups": len(missing_records),
                "scope_note": "Missing-code rows are a separate denominator; not evidence of a missing semantic crosswalk.",
            },
            "fbi_nibrs": {
                **nibrs_manifest,
                "source_snapshot": nibrs_snapshot,
                "parser": "pypdf layout text extractor; listing count guards require 71 Group A and 10 Group B rows.",
            },
        },
    }
    write_json_atomic(MANIFESTS / "latest.json", manifest, pretty=True)
    write_json_atomic(PUBLIC_DATA / "iucr.json", catalog_records, pretty=True)
    write_json_atomic(PUBLIC_DATA / "observations.json", observed_records)
    write_json_atomic(PUBLIC_DATA / "missing_observations.json", missing_records)
    write_json_atomic(PUBLIC_DATA / "association_metrics.json", metric_records)
    write_json_atomic(PUBLIC_DATA / "nibrs.json", nibrs_records, pretty=True)
    write_json_atomic(PUBLIC_DATA / "manifest.json", manifest, pretty=True)
    print(
        json.dumps(
            {
                "catalog_records": len(catalog_records),
                "observations": len(observed_records),
                "nibrs_offenses": len(nibrs_records),
                "nibrs_definitions": nibrs_manifest["definitions_count"],
                "missing_fbi_groups": len(missing_records),
                "active_catalog_records": manifest["sources"]["chicago_iucr_catalog"][
                    "active_records"
                ],
                "retrieved_at": retrieved,
            },
            indent=2,
        )
    )


if __name__ == "__main__":
    main()
