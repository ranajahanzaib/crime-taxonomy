"""Validate checked-in normalized snapshots without contacting source APIs."""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any

from pydantic import BaseModel, ConfigDict, Field, ValidationError

ROOT = Path(__file__).resolve().parents[1]
DATA = ROOT / "data/normalized"
MANIFEST = ROOT / "data/manifests/latest.json"


class IUCR(BaseModel):
    model_config = ConfigDict(extra="allow")
    iucr: str = Field(min_length=1, strict=True)
    primary_description: str
    secondary_description: str
    index_code: str
    active: bool


class Observation(BaseModel):
    model_config = ConfigDict(extra="allow")
    iucr: str = Field(min_length=1, strict=True)
    fbi_code: str = Field(min_length=1, strict=True)
    year: int = Field(ge=1900, le=2200)
    records: int = Field(ge=0)


class NIBRS(BaseModel):
    model_config = ConfigDict(extra="allow")
    namespace: str
    release: str
    code: str = Field(min_length=1, strict=True)
    name: str
    group: str = Field(pattern="^[AB]$")
    category: str | None
    crime_against: str | None
    federal_tribal_only: bool
    definition: str | None
    definition_section: str | None
    source_url: str
    official_definition_available: bool


class MissingObservation(BaseModel):
    model_config = ConfigDict(extra="allow")
    iucr: str = Field(min_length=1, strict=True)
    records: int = Field(gt=0)


class Metrics(BaseModel):
    model_config = ConfigDict(extra="allow")
    iucr: str = Field(min_length=1, strict=True)
    observed_records_with_fbi_code: int = Field(ge=0)
    records_missing_fbi_code: int = Field(ge=0)
    total_records_with_iucr: int = Field(ge=0)
    usable_fbi_code_coverage: float | None = Field(ge=0, le=1)
    distinct_fbi_codes: int = Field(ge=0)
    most_frequent_fbi_code: str | None
    most_frequent_code_records: int = Field(ge=0)
    most_frequent_code_share: float | None = Field(ge=0, le=1)
    mapping_entropy_bits: float | None = Field(ge=0)
    first_observed_year: int | None
    last_observed_year: int | None
    dominant_code_year_stability: float | None = Field(ge=0, le=1)
    years_with_usable_code: int = Field(ge=0)


def load_json(path: Path) -> Any:
    try:
        return json.loads(path.read_text())
    except (OSError, json.JSONDecodeError) as exc:
        raise ValueError(f"{path.relative_to(ROOT)}: {exc}") from exc


def validate_records(path: Path, model: type[BaseModel]) -> list[BaseModel]:
    rows = load_json(path)
    if not isinstance(rows, list):
        raise ValueError(f"{path.relative_to(ROOT)}: expected a JSON array")
    validated = []
    for index, row in enumerate(rows):
        try:
            validated.append(model.model_validate(row))
        except (ValidationError, TypeError) as exc:
            raise ValueError(f"{path.relative_to(ROOT)} record {index}: {exc}") from exc
    return validated


def validate() -> dict[str, int]:
    catalog = validate_records(DATA / "iucr.json", IUCR)
    observations = validate_records(DATA / "observations.json", Observation)
    nibrs = validate_records(DATA / "nibrs.json", NIBRS)
    metrics = validate_records(DATA / "association_metrics.json", Metrics)
    missing = validate_records(DATA / "missing_observations.json", MissingObservation)
    manifest = load_json(MANIFEST)
    if not isinstance(manifest, dict) or not isinstance(manifest.get("sources"), dict):
        raise ValueError(
            "data/manifests/latest.json: expected an object with a sources object"
        )
    for record in catalog:
        if len(record.iucr) != 4:
            raise ValueError(
                f"IUCR code must remain a four-character string: {record.iucr!r}"
            )
    codes = [record.code for record in nibrs]
    if len(codes) != len(set(codes)):
        raise ValueError("data/normalized/nibrs.json: duplicate offense codes")
    if len(catalog) != len(metrics):
        raise ValueError(
            "IUCR catalog and association metrics have different record counts"
        )
    return {
        "iucr": len(catalog),
        "observations": len(observations),
        "nibrs": len(nibrs),
        "association_metrics": len(metrics),
        "missing_observations": len(missing),
    }


if __name__ == "__main__":
    counts = validate()
    print(
        "Normalized source snapshots valid: "
        + ", ".join(f"{name}={count}" for name, count in counts.items())
    )
