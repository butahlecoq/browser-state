"""Unit tests for the structured probe's visible-control gate."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import structured_probe as probe  # noqa: E402


BEFORE_SEARCH = [
    {
        "entity": 18,
        "region": 2,
        "role": "combobox",
        "name": "Search in your own words",
        "value": "Ginza, Tokyo, Tokyo-to, Japan",
    },
    {
        "entity": 20,
        "region": 2,
        "role": "button",
        "name": "Select dates Mon, Dec 7 — Mon, Dec 21",
    },
    {
        "entity": 44,
        "region": 2,
        "role": "button",
        "name": "Number of travelers and rooms. Currently selected: 2 adults · 0 children · 1 room",
    },
]

AFTER_SEARCH = [
    {
        "entity": 14,
        "region": 1,
        "role": "combobox",
        "name": "Search in your own words",
        "value": "Ginza",
    },
    {
        "entity": 16,
        "region": 1,
        "role": "button",
        "name": "Select dates Check-in date — Check-out date",
    },
    {
        "entity": 40,
        "region": 1,
        "role": "button",
        "name": "Number of travelers and rooms. Currently selected: 2 adults · 0 children · 1 room",
    },
]

MIXED_FORMS = [
    {
        "entity": 18,
        "region": 2,
        "role": "combobox",
        "name": "Search in your own words",
        "value": "Ginza, Tokyo, Tokyo-to, Japan",
    },
    {
        "entity": 20,
        "region": 2,
        "role": "button",
        "name": "Select dates Mon, Dec 7 — Check-out date",
    },
    {
        "entity": 14,
        "region": 1,
        "role": "combobox",
        "name": "Search in your own words",
        "value": "Ginza",
    },
    {
        "entity": 16,
        "region": 1,
        "role": "button",
        "name": "Select dates Check-in date — Mon, Dec 21",
    },
]


class DateControlTests(unittest.TestCase):
    def test_unset_control_reports_no_dates(self) -> None:
        check_in, check_out = probe.date_texts(
            {"name": "Select dates Check-in date — Check-out date"}
        )
        self.assertIsNone(check_in)
        self.assertIsNone(check_out)

    def test_partial_control_does_not_invent_checkout(self) -> None:
        check_in, check_out = probe.date_texts(
            {"name": "Select dates Mon, Dec 7 — Check-out date"}
        )
        self.assertEqual(check_in, "Mon, Dec 7")
        self.assertIsNone(check_out)

    def test_dates_match_only_the_requested_day(self) -> None:
        self.assertTrue(probe.matches_requested_date("Mon, Dec 7", "2026-12-07"))
        self.assertFalse(probe.matches_requested_date("Tue, Dec 8", "2026-12-07"))
        self.assertFalse(probe.matches_requested_date("Check-in date", "2026-12-07"))


class ActiveFormTests(unittest.TestCase):
    def test_form_before_search_has_dates_and_destination(self) -> None:
        form = probe.form_state(BEFORE_SEARCH)
        self.assertEqual(form["check_in"], "Mon, Dec 7")
        self.assertEqual(form["check_out"], "Mon, Dec 21")
        self.assertEqual(form["destination"], "Ginza, Tokyo, Tokyo-to, Japan")
        self.assertTrue(form["guests"])

    def test_lost_dates_are_not_recovered_from_a_stale_hero_form(self) -> None:
        form = probe.form_state(AFTER_SEARCH)
        self.assertIsNone(form["check_in"])
        self.assertIsNone(form["check_out"])
        self.assertEqual(form["destination"], "Ginza")

    def test_dates_are_not_merged_across_two_delivered_forms(self) -> None:
        # Both forms survived delivery; the gate must pick one region instead
        # of combining a check-in from one form with a check-out from another.
        form = probe.form_state(MIXED_FORMS)
        self.assertEqual(form["check_in"], "Mon, Dec 7")
        self.assertIsNone(form["check_out"])
        self.assertEqual(form["destination"], "Ginza, Tokyo, Tokyo-to, Japan")


if __name__ == "__main__":
    unittest.main()
