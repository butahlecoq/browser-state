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


B3_DATES = [
    {
        "entity": 18,
        "region": 2,
        "role": "combobox",
        "name": "Search in your own words",
        "value": "Kyoto",
    },
    {
        "entity": 20,
        "region": 2,
        "role": "button",
        "name": "Select dates Mon, Dec 7 — Thu, Dec 10",
    },
    {
        "entity": 44,
        "region": 2,
        "role": "button",
        "name": "Number of travelers and rooms. Currently selected: 2 adults · 0 children · 1 room",
    },
]


SPLIT_DATES = [
    {
        "entity": 236,
        "region": 29,
        "role": "textbox",
        "name": "Ask me anything about travel",
        "visibility": "hidden",
    },
    {
        "entity": 243,
        "region": 31,
        "role": "textbox",
        "name": "Destination, attraction, hotel, etc",
        "value": "Ginza, Tokyo",
        "visibility": "visible",
    },
    {
        "entity": 252,
        "region": 31,
        "role": "textbox",
        "name": "Select date",
        "value": "Mon, Dec 7",
        "visibility": "visible",
    },
    {
        "entity": 253,
        "region": 31,
        "role": "textbox",
        "name": "Select date",
        "value": "Thu, Dec 10",
        "visibility": "visible",
    },
]


class SplitDateTests(unittest.TestCase):
    TASK = {"checkin": "2026-12-07", "checkout": "2026-12-10"}

    def test_two_date_textboxes_fill_both_sides(self) -> None:
        form = probe.form_state(
            SPLIT_DATES,
            'click button "" text="1 room, 2 adults, 0 children"',
        )
        self.assertEqual(form["check_in"], "Mon, Dec 7")
        self.assertEqual(form["check_out"], "Thu, Dec 10")
        self.assertEqual(form["destination"], "Ginza, Tokyo")
        self.assertTrue(form["guests"])

    def test_hidden_assistant_box_does_not_own_the_form(self) -> None:
        self.assertEqual(probe.active_region(SPLIT_DATES), 31)

    def test_guests_can_come_from_the_submitted_url(self) -> None:
        form = probe.form_state(
            SPLIT_DATES,
            "",
            "https://example.test/hotels/list?checkin=2026-12-07&adult=2",
        )
        self.assertTrue(form["guests"])

    def test_unset_default_pair_is_not_the_requested_dates(self) -> None:
        controls = [dict(control) for control in SPLIT_DATES]
        controls[2]["value"] = "Sat, Dec 5"
        controls[3]["value"] = "Sun, Dec 6"
        status = probe.result_status(
            {"url": "https://example.test/hotels/", "actions": []},
            controls,
            self.TASK,
        )
        self.assertIsNotNone(status)
        self.assertIn("dates=missing", status)


class CollapseSetDatesTests(unittest.TestCase):
    TASK = {"checkin": "2026-12-07", "checkout": "2026-12-10"}

    def test_set_dates_hide_the_day_grid_but_keep_the_control(self) -> None:
        surface = "\n".join(
            [
                '#1 e1 r1 click button "Select dates Mon, Dec 7 — Thu, Dec 10"',
                '#2 e2 r1 click checkbox "Monday, December 7, 2026"',
                '#3 e2 r1 click checkbox "Thursday, December 10, 2026"',
                '#4 e3 r1 click button "Search"',
            ]
        )
        collapsed, hidden = probe.collapse_set_dates(
            surface, B3_DATES, self.TASK
        )
        self.assertEqual(hidden, 2)
        self.assertIn("Select dates", collapsed)
        self.assertIn('"Search"', collapsed)
        self.assertNotIn("December 7", collapsed)

    def test_wrong_dates_leave_the_grid_visible(self) -> None:
        surface = '#2 e2 r1 click checkbox "Monday, December 7, 2026"'
        collapsed, hidden = probe.collapse_set_dates(
            surface, AFTER_SEARCH, self.TASK
        )
        self.assertEqual(hidden, 0)
        self.assertEqual(collapsed, surface)


class PricedRowsTests(unittest.TestCase):
    def test_keeps_priced_rows_and_skips_calendar_text(self) -> None:
        observed = {
            "data": [
                {"label": "Hotel Forza", "text": "€95.37"},
                {"label": "Sun Mon Tue", "text": "Sun | Mon | Tue"},
                {"label": "No price", "text": "unknown"},
            ]
        }
        self.assertEqual(
            probe.priced_rows(observed),
            [{"name": "Hotel Forza", "price": "€95.37"}],
        )


class ResultStatusTests(unittest.TestCase):
    TASK = {"checkin": "2026-12-07", "checkout": "2026-12-10", "sort": "price_asc"}

    def test_set_dates_with_missing_sort_are_not_ready(self) -> None:
        status = probe.result_status(
            {"url": "https://example.test/city/jp/kyoto.html", "actions": []},
            B3_DATES,
            self.TASK,
        )
        self.assertIsNotNone(status)
        self.assertIn("dates=set", status)
        self.assertIn("sort=missing", status)
        self.assertNotIn("READY", status)

    def test_set_dates_and_price_sort_are_ready(self) -> None:
        status = probe.result_status(
            {
                "url": "https://example.test/city/jp/kyoto.html",
                "actions": [{"name": "Sort by: Price (lowest first)"}],
            },
            B3_DATES,
            self.TASK,
        )
        self.assertIsNotNone(status)
        self.assertIn("sort=price_asc", status)
        self.assertIn("READY", status)

    def test_missing_dates_are_not_ready(self) -> None:
        status = probe.result_status(
            {"url": "https://example.test/city/jp/kyoto.html", "actions": []},
            AFTER_SEARCH,
            self.TASK,
        )
        self.assertIsNotNone(status)
        self.assertIn("dates=missing", status)
        self.assertNotIn("READY", status)

    def test_non_result_page_has_no_status(self) -> None:
        self.assertIsNone(
            probe.result_status(
                {"url": "https://example.test/", "actions": []},
                B3_DATES,
                self.TASK,
            )
        )


class SortStateTests(unittest.TestCase):
    def test_price_ascending_is_read_from_a_control(self) -> None:
        controls = [
            {"name": "Sort by: Recommended", "value": None},
            {"name": "Sort by: Price (lowest first)", "value": None},
        ]
        self.assertEqual(probe.sort_state({}, controls), "price_asc")

    def test_recommended_sort_is_not_price_order(self) -> None:
        controls = [{"name": "Sort by: Recommended", "value": "recommended"}]
        self.assertIsNone(probe.sort_state({}, controls))

    def test_price_order_can_come_from_a_delivered_action(self) -> None:
        snapshot = {"actions": [{"name": "Sort by: Price (lowest first)"}]}
        self.assertEqual(probe.sort_state(snapshot, []), "price_asc")

    def test_an_unselected_price_option_is_not_a_sort(self) -> None:
        snapshot = {"actions": [{"name": "Price (lowest first)"}]}
        self.assertIsNone(probe.sort_state(snapshot, []))

    def test_missing_sort_stays_unknown(self) -> None:
        self.assertIsNone(probe.sort_state({"actions": []}, []))


if __name__ == "__main__":
    unittest.main()
