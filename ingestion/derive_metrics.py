"""Refresh observation denominators and metrics using the existing source snapshot."""

from __future__ import annotations

import json
from datetime import datetime, timezone

import httpx
import polars as pl

from analysis import build_association_metrics
from ingest import (
    CRIMES_ID,
    MANIFESTS,
    NORMALIZED,
    PUBLIC_DATA,
    get_json,
    write_json_atomic,
    write_snapshot,
)


def main() -> None:
    catalog = json.loads((NORMALIZED / "iucr.json").read_text())
    observations = json.loads((NORMALIZED / "observations.json").read_text())
    url = f"https://data.cityofchicago.org/resource/{CRIMES_ID}.json"
    retrieved = datetime.now(timezone.utc).isoformat(timespec="seconds")
    with httpx.Client(
        timeout=90,
        headers={"User-Agent": "CrimeTaxonomy/0.1 (reproducible public-data research)"},
    ) as client:
        rows = get_json(
            client,
            url,
            {
                "$select": "iucr,count(*) as records",
                "$where": "iucr IS NOT NULL",
                "$group": "iucr",
                "$order": "iucr",
                "$limit": 5000,
            },
        )
    frame = pl.DataFrame(rows).with_columns(
        pl.col("iucr").cast(pl.String), pl.col("records").cast(pl.UInt64)
    )
    totals = frame.sort("iucr").to_dicts()
    source_payload = json.dumps(
        rows, ensure_ascii=False, separators=(",", ":")
    ).encode()
    snapshot = write_snapshot("chicago-iucr-totals", source_payload, retrieved, url)
    total_counts = {row["iucr"]: int(row["records"]) for row in totals}
    metrics, missing = build_association_metrics(catalog, observations, total_counts)

    manifest_path = MANIFESTS / "latest.json"
    manifest = json.loads(manifest_path.read_text())
    manifest["sources"]["chicago_iucr_totals"] = {
        "dataset_id": CRIMES_ID,
        "aggregation": "count by IUCR across all Chicago-published FBI-field values",
        "groups": len(totals),
        "retrieved_at": retrieved,
        "source_snapshot": snapshot,
    }
    manifest["sources"]["chicago_missing_fbi_code_observations"] = {
        "dataset_id": CRIMES_ID,
        "aggregation": "all-IUCR count minus valid Chicago FBI-field observation groups",
        "groups": len(missing),
        "derived_at": retrieved,
        "scope_note": "Missing-code source rows are not evidence of a missing semantic crosswalk.",
    }
    manifest["sources"]["chicago_observation_analysis"] = {
        "derived_at": retrieved,
        "metric_rows": len(metrics),
        "observation_snapshot": manifest["sources"]["chicago_crime_observations"].get(
            "source_snapshot"
        ),
        "denominator_snapshot": snapshot,
        "metrics": [
            "association_share",
            "usable_fbi_code_coverage",
            "Shannon_entropy_bits",
            "year_range",
            "dominant_code_year_stability",
        ],
    }
    write_json_atomic(NORMALIZED / "missing_observations.json", missing)
    write_json_atomic(NORMALIZED / "association_metrics.json", metrics)
    write_json_atomic(manifest_path, manifest, pretty=True)
    write_json_atomic(PUBLIC_DATA / "missing_observations.json", missing)
    write_json_atomic(PUBLIC_DATA / "association_metrics.json", metrics)
    write_json_atomic(PUBLIC_DATA / "manifest.json", manifest, pretty=True)
    print(
        json.dumps(
            {
                "total_iuc_codes": len(totals),
                "metrics": len(metrics),
                "missing_code_iucrs": len(missing),
                "retrieved_at": retrieved,
            },
            indent=2,
        )
    )


if __name__ == "__main__":
    main()
