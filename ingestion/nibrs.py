"""Parse the FBI's versioned NIBRS offense listing and definitions."""

from __future__ import annotations

import hashlib
import io
import re
from typing import Any

from pypdf import PdfReader

NIBRS_MANUAL_URL = (
    "https://le.fbi.gov/file-repository/nibrs-user-manual-2025-0-062625.pdf"
)
RELEASE = "2025.0"
CODE_ROW = re.compile(
    r"^\s+(.+?)\s{2,}(\d{3}|\d{2}[A-Z])\s{2,}(Person|Property|Society|Not a Crime)\s{2,}(.+?)\s*$"
)
GROUP_B_ROW = re.compile(r"^\s+(.+?)\s{2,}(90[A-Z])\s{2,}(.+?)\s*$")
DEFINITION_HEADING = re.compile(r"^\s*(\d{3}|\d{2}[A-Z])\s+(.+?)\s*$")
PAGE_FOOTER = re.compile(r"^\s*\d{2}/\d{2}/\d{4}.*2025\.0 NIBRS User Manual")


def _sections(pdf_bytes: bytes) -> tuple[str, str]:
    reader = PdfReader(io.BytesIO(pdf_bytes))
    pages = [page.extract_text(extraction_mode="layout") or "" for page in reader.pages]
    all_text = "\n".join(pages)
    marker = "2.3 Group A and Group B Offense Listing"
    definition_start = all_text.rfind("2.4 Offense Definitions")
    start = all_text.rfind(marker, 0, definition_start)
    if start < 0 or definition_start < 0:
        raise ValueError("FBI manual is missing expected NIBRS sections 2.3 or 2.4")
    definition_end = all_text.find("2.5 Offense Lookup Table", definition_start)
    if definition_end < 0:
        raise ValueError("FBI manual is missing expected NIBRS section 2.5")
    return all_text[start:definition_start], all_text[definition_start:definition_end]


def _listed_offenses(listing: str) -> list[dict[str, Any]]:
    current_group: str | None = None
    current_category: str | None = None
    records: list[dict[str, Any]] = []
    pending_converted_code: str | None = None
    pending_label = ""
    for line in listing.splitlines():
        stripped = line.strip()
        if stripped == "Group A Offenses":
            current_group, current_category, pending_label = "A", None, ""
            continue
        if stripped == "Group B Offenses":
            current_group, current_category, pending_label = "B", None, ""
            continue
        if current_group is None or not stripped or "*Denotes offenses" in stripped:
            continue
        if (
            PAGE_FOOTER.match(line)
            or "2025.0 NIBRS User Manual" in stripped
            or stripped
            in {"Offense", "Code", "Against", "Based on", "NCIC Offense Code"}
        ):
            continue

        if current_group == "A" and stripped in {"11B", "11C"}:
            pending_converted_code = stripped
            continue
        if current_group == "A" and pending_converted_code and "to 11A" in stripped:
            label = stripped.split("to 11A", 1)[0].strip()
            crime_against = "Person" if "Person" in stripped else None
            records.append(
                {
                    "namespace": "fbi-nibrs",
                    "release": RELEASE,
                    "code": pending_converted_code,
                    "name": label.rstrip("*"),
                    "group": "A",
                    "category": current_category,
                    "crime_against": crime_against,
                    "federal_tribal_only": label.endswith("*"),
                    "converted_to": "11A",
                    "definition": None,
                    "definition_section": None,
                    "source_url": NIBRS_MANUAL_URL,
                }
            )
            pending_converted_code = None
            continue

        row = CODE_ROW.match(line) if current_group == "A" else GROUP_B_ROW.match(line)
        if row:
            if current_group == "A":
                name, code, crime_against, _ncic = row.groups()
            else:
                name, code, _ncic = row.groups()
                crime_against = None
            if pending_label:
                name = pending_label + " " + name
                pending_label = ""
            records.append(
                {
                    "namespace": "fbi-nibrs",
                    "release": RELEASE,
                    "code": code,
                    "name": name.strip().rstrip("*"),
                    "group": current_group,
                    "category": current_category,
                    "crime_against": crime_against,
                    "federal_tribal_only": name.rstrip().endswith("*"),
                    "definition": None,
                    "definition_section": None,
                    "source_url": NIBRS_MANUAL_URL,
                }
            )
            continue

        # In the FBI's two-column table extraction, category rows have less
        # indentation than offense rows. Keep the table hierarchy from source.
        indent = len(line) - len(line.lstrip())
        if (
            indent <= 5
            and not stripped.startswith("*")
            and not stripped.startswith("2.")
        ):
            if not re.match(
                r"^(\d{2}/\d{2}/\d{4}|NIBRS|Crime|Against|Based on)$", stripped
            ):
                current_category = stripped
                pending_label = ""
        elif (
            indent >= 6
            and not re.search(
                r"\b(?:\d{3}|\d{2}[A-Z]|Person|Property|Society|None|Various)\b",
                stripped,
            )
            and "Converts" not in stripped
        ):
            # A few offense labels wrap onto the following line in the source PDF.
            if records and records[-1]["category"] == current_category:
                records[-1]["name"] += " " + stripped
                records[-1]["name"] = records[-1]["name"].rstrip("*")
            else:
                pending_label = stripped
    if (
        sum(row["group"] == "A" for row in records) != 71
        or sum(row["group"] == "B" for row in records) != 10
    ):
        raise ValueError(
            f"FBI offense listing parse was incomplete: found {len(records)} rows"
        )
    codes = [row["code"] for row in records]
    if len(codes) != len(set(codes)):
        duplicates = sorted(code for code in set(codes) if codes.count(code) > 1)
        raise ValueError(f"Duplicate FBI NIBRS offense codes: {duplicates}")
    if any(not row["category"] for row in records):
        raise ValueError("FBI offense listing has rows without a category")
    return records


def _definitions(section: str, records: list[dict[str, Any]]) -> None:
    by_code = {row["code"]: row for row in records}
    lines = section.splitlines()
    in_group_a = False
    in_group_b = False
    for index, line in enumerate(lines):
        stripped = line.strip()
        if stripped == "Group A Offenses":
            in_group_a, in_group_b = True, False
            continue
        if stripped == "Group B Offenses":
            in_group_a, in_group_b = False, True
            continue
        if not (in_group_a or in_group_b):
            continue
        heading = DEFINITION_HEADING.match(line)
        if not heading or heading.group(1) not in by_code:
            continue
        code = heading.group(1)
        paragraph: list[str] = []
        for following in lines[index + 1 :]:
            if not following.strip():
                if paragraph:
                    break
                continue
            if PAGE_FOOTER.match(following):
                continue
            if DEFINITION_HEADING.match(following):
                break
            paragraph.append(following.strip())
        definition = re.sub(r"\s+", " ", " ".join(paragraph)).strip()
        if definition and not by_code[code]["definition"]:
            by_code[code]["definition"] = definition
            by_code[code]["definition_section"] = "2025.0 NIBRS User Manual, §2.4"


def parse_nibrs_pdf(pdf_bytes: bytes) -> tuple[list[dict[str, Any]], dict[str, Any]]:
    listing, definitions = _sections(pdf_bytes)
    records = _listed_offenses(listing)
    _definitions(definitions, records)
    if not any(row["definition"] for row in records):
        raise ValueError("FBI manual offense definitions could not be extracted")
    for row in records:
        if row.get("converted_to"):
            row["status"] = "converted"
            row["source_note"] = (
                "The manual states this code is reclassified and recoded under 11A for reporting purposes."
            )
            row["definition"] = None
            row["definition_section"] = None
        row["official_definition_available"] = row["definition"] is not None
    manifest = {
        "namespace": "fbi-nibrs",
        "release": RELEASE,
        "title": "2025.0 NIBRS User Manual",
        "source_url": NIBRS_MANUAL_URL,
        "publication_date": "2025-06-23",
        "effective_date": None,
        "sha256": hashlib.sha256(pdf_bytes).hexdigest(),
        "record_count": len(records),
        "group_a_count": sum(row["group"] == "A" for row in records),
        "group_b_count": sum(row["group"] == "B" for row in records),
        "definitions_count": sum(
            row["official_definition_available"] for row in records
        ),
        "note": "Official 2025.0 FBI NIBRS manual release. No effective date is asserted where the manual does not specify one.",
    }
    return records, manifest
