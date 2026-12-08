"""Derive auditable association metrics from grouped source observations."""

from __future__ import annotations

import math
from typing import Any


def build_association_metrics(
    catalog: list[dict[str, Any]],
    observations: list[dict[str, Any]],
    total_counts: dict[str, int],
) -> tuple[list[dict[str, Any]], list[dict[str, Any]]]:
    """Return per-IUCR metrics and missing-field counts with validated totals."""
    pair_counts: dict[str, dict[str, int]] = {}
    year_counts: dict[str, dict[int, dict[str, int]]] = {}
    valid_counts: dict[str, int] = {}
    for observation in observations:
        iucr = str(observation["iucr"])
        fbi = str(observation["fbi_code"])
        year = int(observation["year"])
        count = int(observation["records"])
        pair_counts.setdefault(iucr, {})[fbi] = (
            pair_counts.setdefault(iucr, {}).get(fbi, 0) + count
        )
        distribution = year_counts.setdefault(iucr, {}).setdefault(year, {})
        distribution[fbi] = distribution.get(fbi, 0) + count
        valid_counts[iucr] = valid_counts.get(iucr, 0) + count

    missing = []
    for iucr, total in sorted(total_counts.items()):
        residual = int(total) - valid_counts.get(iucr, 0)
        if residual < 0:
            raise ValueError(
                f"Observed Chicago FBI groups exceed all IUCR records for {iucr}"
            )
        if residual:
            missing.append({"iucr": iucr, "records": residual})
    missing_counts = {row["iucr"]: row["records"] for row in missing}

    metrics = []
    for classification in catalog:
        iucr = str(classification["iucr"])
        counts = pair_counts.get(iucr, {})
        with_code = sum(counts.values())
        without_code = missing_counts.get(iucr, 0)
        total = int(total_counts.get(iucr, with_code + without_code))
        ordered = sorted(counts.items(), key=lambda item: (-item[1], item[0]))
        top_code, top_count = ordered[0] if ordered else (None, 0)
        entropy = (
            -sum(
                (count / with_code) * math.log2(count / with_code)
                for count in counts.values()
            )
            if with_code
            else None
        )
        if entropy is not None and abs(entropy) < 1e-12:
            entropy = 0.0
        by_year = year_counts.get(iucr, {})
        stability = (
            sum(
                max(distribution, key=lambda code: (distribution[code], code))
                == top_code
                for distribution in by_year.values()
            )
            / len(by_year)
            if by_year and top_code
            else None
        )
        years = list(by_year)
        metrics.append(
            {
                "iucr": iucr,
                "observed_records_with_fbi_code": with_code,
                "records_missing_fbi_code": without_code,
                "total_records_with_iucr": total,
                "usable_fbi_code_coverage": with_code / total if total else None,
                "distinct_fbi_codes": len(counts),
                "most_frequent_fbi_code": top_code,
                "most_frequent_code_records": top_count,
                "most_frequent_code_share": top_count / with_code
                if with_code
                else None,
                "mapping_entropy_bits": entropy,
                "first_observed_year": min(years) if years else None,
                "last_observed_year": max(years) if years else None,
                "dominant_code_year_stability": stability,
                "years_with_usable_code": len(by_year),
            }
        )
    return metrics, missing
