"""PostgreSQL import safety checks."""

from __future__ import annotations

import hashlib
import json
import os
import shutil
import tempfile
import unittest
from pathlib import Path

import psycopg

from load_postgres import (
    ROOT,
    QuarantineRecord,
    import_to_postgres,
    prepare_import,
    validate_array,
)
from validate_sources import Observation

DATABASE_URL = os.environ.get("DATABASE_URL")


def make_import_fixture(root: Path) -> Path:
    """Copy normalized inputs and provide checksum-valid local raw snapshots."""
    data_dir = root / "data"
    normalized_dir = data_dir / "normalized"
    normalized_dir.mkdir(parents=True)
    for filename in (
        "iucr.json",
        "observations.json",
        "nibrs.json",
        "association_metrics.json",
        "missing_observations.json",
    ):
        shutil.copy2(ROOT / "data/normalized" / filename, normalized_dir / filename)

    manifest = json.loads((ROOT / "data/manifests/latest.json").read_text())
    raw_dir = data_dir / "raw"
    raw_dir.mkdir()
    for source_key, snapshot_key in (
        ("chicago_iucr_catalog", "catalog_snapshot"),
        ("chicago_crime_observations", "source_snapshot"),
        ("chicago_iucr_totals", "source_snapshot"),
        ("fbi_nibrs", "source_snapshot"),
    ):
        snapshot = manifest["sources"][source_key][snapshot_key]
        payload = f"test source artifact: {source_key}\n".encode()
        filename = f"{source_key}.snapshot"
        (raw_dir / filename).write_bytes(payload)
        snapshot.update(
            {
                "file": f"data/raw/{filename}",
                "sha256": hashlib.sha256(payload).hexdigest(),
                "bytes": len(payload),
            }
        )

    manifest_dir = data_dir / "manifests"
    manifest_dir.mkdir()
    (manifest_dir / "latest.json").write_text(json.dumps(manifest), encoding="utf-8")
    reviews = ROOT / "data/curated/mapping_reviews.json"
    if reviews.exists():
        curated_dir = data_dir / "curated"
        curated_dir.mkdir()
        shutil.copy2(reviews, curated_dir / reviews.name)
    return root


class ImportPreparationTests(unittest.TestCase):
    def test_snapshot_fixture_has_verified_provenance(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            bundle = prepare_import(make_import_fixture(Path(directory)))
        self.assertEqual([], bundle.quarantine)
        self.assertEqual(4, len(bundle.snapshots))
        self.assertGreater(len(bundle.catalog), 0)
        self.assertGreater(len(bundle.observations), 0)
        self.assertGreater(len(bundle.nibrs), 0)
        self.assertEqual(64, len(bundle.run_key))
        self.assertEqual("1", bundle.run_manifest["normalized_schema_version"])
        self.assertIn("nibrs", bundle.run_manifest["normalized_schemas"])
        self.assertIn("database_importer", bundle.run_manifest["parser_metadata"])

    def test_invalid_records_are_quarantined_without_dropping_valid_rows(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            data_dir = root / "data/normalized"
            data_dir.mkdir(parents=True)
            (data_dir / "observations.json").write_text(
                json.dumps(
                    [
                        {"iucr": "0110", "fbi_code": "01A", "year": 2025, "records": 4},
                        {
                            "iucr": "0110",
                            "fbi_code": "01A",
                            "year": 1800,
                            "records": -1,
                        },
                    ]
                ),
                encoding="utf-8",
            )
            quarantine: list[QuarantineRecord] = []
            rows = validate_array(root, "observations.json", Observation, quarantine)

        self.assertEqual(1, len(rows))
        self.assertEqual(1, len(quarantine))
        self.assertEqual(1, quarantine[0].record_number)


@unittest.skipUnless(
    DATABASE_URL, "DATABASE_URL is required for PostgreSQL integration"
)
class PostgresImportTests(unittest.TestCase):
    def test_failed_publish_rolls_back_then_resumes_idempotently(self) -> None:
        assert DATABASE_URL
        with tempfile.TemporaryDirectory() as directory:
            root = make_import_fixture(Path(directory))
            bundle = prepare_import(root)
            with psycopg.connect(DATABASE_URL, autocommit=True) as connection:
                connection.execute(
                    """
                CREATE OR REPLACE FUNCTION reject_import_observation()
                RETURNS trigger LANGUAGE plpgsql AS $$
                BEGIN
                  RAISE EXCEPTION 'forced import rollback test';
                END;
                $$
                """
                )
                connection.execute(
                    "CREATE TRIGGER reject_import_observation_trigger "
                    "BEFORE INSERT ON classification_observations "
                    "FOR EACH ROW EXECUTE FUNCTION reject_import_observation()"
                )

                try:
                    with self.assertRaises(psycopg.Error):
                        import_to_postgres(DATABASE_URL, root)
                finally:
                    connection.execute(
                        "DROP TRIGGER IF EXISTS reject_import_observation_trigger "
                        "ON classification_observations"
                    )
                    connection.execute(
                        "DROP FUNCTION IF EXISTS reject_import_observation()"
                    )

                run = connection.execute(
                    "SELECT id, status FROM ingestion_runs WHERE run_key=%s",
                    (bundle.run_key,),
                ).fetchone()
                self.assertIsNotNone(run)
                run_id, status = run
                self.assertEqual("failed", status)
                for snapshot in bundle.snapshots:
                    self.assertIsNone(
                        connection.execute(
                            "SELECT id FROM taxonomy_releases WHERE id=%s",
                            (snapshot.release_id,),
                        ).fetchone()
                    )

                result = import_to_postgres(DATABASE_URL, root, resume_run=run_id)
                self.assertEqual("succeeded", result["status"])
                self.assertEqual(run_id, result["run_id"])
                repeated = import_to_postgres(DATABASE_URL, root)
                self.assertTrue(repeated["reused"])

                persisted = connection.execute(
                    "SELECT status FROM ingestion_runs WHERE id=%s", (run_id,)
                ).fetchone()
                self.assertEqual(("succeeded",), persisted)
                self.assertGreater(
                    connection.execute(
                        "SELECT count(*) FROM classification_observations"
                    ).fetchone()[0],
                    0,
                )
                self.assertEqual(
                    0,
                    connection.execute(
                        "SELECT count(*) FROM taxonomy_changes WHERE to_release_id = ANY(%s)",
                        ([snapshot.release_id for snapshot in bundle.snapshots],),
                    ).fetchone()[0],
                )


if __name__ == "__main__":
    unittest.main()
