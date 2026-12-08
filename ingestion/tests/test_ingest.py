import json
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from pydantic import ValidationError

from analysis import build_association_metrics
from ingest import IUCRRecord


class IUCRValidationTests(unittest.TestCase):
    def test_preserves_leading_zeroes(self):
        record = IUCRRecord.model_validate(
            {
                "iucr": "0110",
                "primary_description": "HOMICIDE",
                "secondary_description": "FIRST DEGREE MURDER",
                "index_code": "I",
                "active": True,
            }
        )
        self.assertEqual(record.iucr, "0110")

    def test_rejects_numeric_codes_that_would_lose_zeroes(self):
        with self.assertRaises(ValidationError):
            IUCRRecord.model_validate(
                {
                    "iucr": 110,
                    "primary_description": "HOMICIDE",
                    "secondary_description": "FIRST DEGREE MURDER",
                    "index_code": "I",
                    "active": True,
                }
            )

    def test_official_nibrs_snapshot_has_expected_release_codes(self):
        snapshot = Path(__file__).resolve().parents[2] / "data/normalized/nibrs.json"
        records = json.loads(snapshot.read_text())
        by_code = {row["code"]: row for row in records}
        self.assertEqual(sum(row["group"] == "A" for row in records), 71)
        self.assertEqual(sum(row["group"] == "B" for row in records), 10)
        self.assertEqual(len(records), 81)
        self.assertEqual(by_code["09A"]["name"], "Murder and Nonnegligent Manslaughter")
        self.assertTrue(
            by_code["720"]["definition"].startswith("The completion of or attempt")
        )
        self.assertEqual(by_code["11B"]["converted_to"], "11A")
        self.assertIsNone(by_code["11B"]["definition"])
        self.assertTrue(all(row["namespace"] == "fbi-nibrs" for row in records))

    def test_observed_entropy_shares_missing_denominator_and_year_stability(self):
        catalog = [{"iucr": "0110"}]
        observations = [
            {"iucr": "0110", "fbi_code": "01A", "year": 2020, "records": 2},
            {"iucr": "0110", "fbi_code": "02A", "year": 2021, "records": 2},
        ]
        metrics, missing = build_association_metrics(catalog, observations, {"0110": 6})
        self.assertEqual(missing, [{"iucr": "0110", "records": 2}])
        self.assertEqual(metrics[0]["mapping_entropy_bits"], 1.0)
        self.assertEqual(metrics[0]["most_frequent_code_share"], 0.5)
        self.assertAlmostEqual(metrics[0]["usable_fbi_code_coverage"], 2 / 3)
        self.assertEqual(metrics[0]["dominant_code_year_stability"], 0.5)

    def test_unobserved_iucr_zero_denominator_safe(self):
        catalog = [{"iucr": "1696"}]
        observations = []
        metrics, missing = build_association_metrics(catalog, observations, {"1696": 0})
        self.assertEqual(missing, [])
        self.assertIsNone(metrics[0]["usable_fbi_code_coverage"])
        self.assertIsNone(metrics[0]["mapping_entropy_bits"])
        self.assertEqual(metrics[0]["observed_records_with_fbi_code"], 0)
        self.assertEqual(metrics[0]["distinct_fbi_codes"], 0)

    def test_invalid_residual_raises_value_error(self):
        catalog = [{"iucr": "0110"}]
        observations = [
            {"iucr": "0110", "fbi_code": "01A", "year": 2020, "records": 10}
        ]
        with self.assertRaises(ValueError):
            build_association_metrics(catalog, observations, {"0110": 5})


if __name__ == "__main__":
    unittest.main()
