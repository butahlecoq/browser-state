#!/usr/bin/env python3
"""Structured-decision probe for the live search flow.

This is an operator spike for #41, not the measured runner. It owns the browser
through `state-harness`, gives the model one compact observation per turn, and
executes exactly one JSON decision. The model has no tools, so it cannot pick a
stale action id or call `state_read` without an argument.

Usage:
    python3 scripts/structured_probe.py [--task B1] [--max-actions 1000]
        [--max-seconds 240] [--token-budget 10000000]
        [--consent-seed docs/live/consent/booking.json] [--out PATH]

The consent seed is applied to the fresh state browser before the first
navigation. The driver accepts a district or landmark page as the result
surface when it shows both dates and three priced properties; hotel detail
pages do not count.
"""

from __future__ import annotations

import argparse
import json
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))
import live_smoke as base  # noqa: E402
from live_probe import Client  # noqa: E402

MODEL = base.MODEL
ROOT = Path("/tmp")

TASKS: dict[str, dict[str, Any]] = {
    "B1": {
        "root": "https://www.booking.com",
        "destination": "Ginza, Tokyo",
        "checkin": "2026-12-07",
        "checkout": "2026-12-21",
        "goal": (
            "Hotel in Ginza, Tokyo, next Monday, 14 nights, 2 adults. "
            "Report three hotel names with their total prices."
        ),
    },
    "B3": {
        "root": "https://www.booking.com",
        "destination": "Kyoto",
        "checkin": "2026-12-07",
        "checkout": "2026-12-10",
        "sort": "price_asc",
        "goal": (
            "Hotel in Kyoto, 3 nights starting next Monday, 2 adults. "
            "Sort by lowest total price. Report three hotel names with their "
            "total prices from the current results list."
        ),
    },
    "Q1": {
        "root": "https://www.booking.com",
        "destination": "Ginza, Tokyo",
        "checkin": "2026-12-07",
        "checkout": "2026-12-21",
        "goal": (
            "Guided QA diagnostic: hotel in Ginza, Tokyo, 14 nights starting "
            "2026-12-07, 2 adults. Follow the ideal path and report the first "
            "mismatch instead of inventing. Steps: (1) click the destination "
            "field and type Ginza, Tokyo; (2) choose the plain Ginza, Tokyo "
            "suggestion; (3) click the dates control once; (4) choose the "
            "December 7, 2026 check-in day; (5) choose the December 21, 2026 "
            "check-out day; (6) click Search in the same region as the form; "
            "(7) on the district results page, read three property cards with "
            "their total prices and answer. Expected: a district page with both "
            "dates set and at least three priced properties."
        ),
    },
    "T1": {
        "root": "https://us.trip.com",
        "destination": "Ginza, Tokyo",
        "checkin": "2026-12-07",
        "checkout": "2026-12-21",
        "goal": (
            "Hotel in Ginza, Tokyo, next Monday, 14 nights, 2 adults. "
            "Report three hotel names with their total prices."
        ),
    },
}

SYSTEM = """You are a browser agent completing a shallow travel-search task.
You receive one observation and reply with exactly one JSON object, no markdown
and no prose. No tools are available; the runner executes your decision.

Set the destination, dates, guests, filters, and sorting through the page's own
controls. Never use a URL that already encodes the search. Do not open a hotel
detail page, log in, book, pay, or enter personal data. Report only facts visible
in the observation. Never invent a property, price, date, or filter state.

Decisions:
{"decision":"act","action":12,"value":"Ginza, Tokyo"}
{"decision":"act","role":"option","name":"Ginza Tokyo, Tokyo-to, Japan"}
{"decision":"entities","region":12,"include_fields":true}
{"decision":"expand","region":12}
{"decision":"answer","properties":[{"name":"...","total_price":"..."}]}
{"decision":"give_up","reason":"..."}

Use "value" only when the chosen action kind is fill. Ids can expire when the
page re-renders; when that happens, name the role and the exact action name
instead of the id. Prefer the smallest action that makes progress. When three
priced properties are visible, answer.

How to search:
- If a consent or sign-in sheet is open, close or decline it first.
- Fill the destination control once with the district and city only. If a
  suggestion list appears, click the plain place suggestion that names the
  district, not an AI or hotel suggestion.
- Do not put dates, guests, or the whole task into the destination field.
- For dates, click the control whose name mentions dates, check-in, or
  check-out once, then click the day cells named with the full date. When the
  day cells are already listed, the calendar is open: do not click the date
  control again.
- If the date control already shows both requested dates, do not click it or a
  day cell; the dates are set. Apply the requested sort once and answer from
  the results. Never repeat a Search that already produced the requested dates.
- Click Search only after both dates are chosen, and only on the Search in the
  same region as the destination and date controls. The page repeats control
  names in other sections; the region tag (`r2`, `r4`) tells them apart.
- Booking may route a city, district, or landmark selection to `/city/...`,
  `/district/...`, or `/landmark/...` instead of `/searchresults`. That page is
  the result surface when it shows both dates and three or more priced
  properties: answer there.
- Do not change language, currency, filters, or sort unless the task asks.
- Never repeat an action that changed nothing; use the new observation.

The observation is generic: URL, TITLE, REGIONS, ACTIONS, OMITTED, raw field
values, and a DATA preview ranked by structured facts. It does not contain
task-specific FORM, CALENDAR, or PRICED sections. Use the actions and the page
state to complete the task. You own the stop condition: answer when you believe
the task is satisfied, or give_up with a concrete reason. The harness will not
guess whether the page is “ready”; the oracle is checked after the attempt.
If an action produced no visible change, choose a different action, expand a
different region, answer, or give_up. Do not repeat the exact same no-effect
action."""


def write_workspace(workspace: Path) -> None:
    shutil.rmtree(workspace, ignore_errors=True)
    agent_dir = workspace / ".opencode" / "agents"
    agent_dir.mkdir(parents=True)
    (agent_dir / "decide.md").write_text(
        "---\n"
        "description: structured decision agent\n"
        "mode: primary\n"
        f"model: {MODEL}\n"
        "steps: 2\n"
        "permissions:\n"
        '  - action: "*"\n'
        '    resource: "*"\n'
        "    effect: deny\n"
        "---\n\n" + SYSTEM,
    )
    (agent_dir / "verify.md").write_text(
        "---\n"
        "description: independent answer verifier\n"
        "mode: primary\n"
        f"model: {MODEL}\n"
        "steps: 2\n"
        "permissions:\n"
        '  - action: "*"\n'
        '    resource: "*"\n'
        "    effect: deny\n"
        "---\n\n"
        "You are an independent verifier. Check only whether the proposed answer\n"
        "is fully supported by the observation and satisfies the task. Do not use\n"
        "outside knowledge. Check required dates, quantities, counts, coverage, and\n"
        "whether the final page is the expected result surface. Return exactly one\n"
        "JSON object: {\"decision\":\"verify\",\"valid\":true|false,\"missing\":\"...\"}.\n",
    )


def fact_text(fact: Any) -> str | None:
    if isinstance(fact, dict) and fact.get("kind") == "text":
        value = str(fact.get("value") or "").strip()
        return value or None
    return None


PRICE_TEXT = re.compile(r"[€$£¥]\s?\d")


def priced_rows(observed: dict[str, Any]) -> list[dict[str, str]]:
    """Priced rows from the same DATA preview the model sees.

    A result card can be a container with no action, and an FAQ row can carry a
    price-like string; reading the delivered preview keeps the oracle tied to
    the visible evidence instead of every readable entity in the state.
    """
    rows: list[dict[str, str]] = []
    for item in observed.get("data", []):
        label = str(item.get("label") or "").strip()
        text = str(item.get("text") or "").strip()
        if label and PRICE_TEXT.search(text):
            rows.append({"name": label, "price": text})
    return rows


def field_values(client: Client, snapshot: dict[str, Any]) -> dict[int, str]:
    values: dict[int, str] = {}
    for entity in snapshot.get("entities", []):
        if entity.get("role") not in ("textbox", "combobox", "searchbox"):
            continue
        try:
            detail = client.tool("state_read", {"entity_id": entity["id"]})
        except SystemExit:
            continue
        value = fact_text(detail.get("facts", {}).get("value"))
        if value:
            for action_id in entity.get("actions", []):
                values[action_id] = value
    return values


def shown(control: dict[str, Any]) -> bool:
    """Whether a control preview is visible, not just present in the state."""
    return str(control.get("visibility") or "").lower() != "hidden"


def control_text(control: dict[str, Any]) -> str:
    return " ".join(
        str(control.get(field) or "") for field in ("name", "value")
    ).lower()


def active_region(controls: list[dict[str, Any]]) -> int | None:
    """Region that owns the visible destination field.

    A page can keep more than one search form (a hero form plus a sticky or
    city form), and a hidden assistant box can appear before the real form.
    The active form is the region of the visible destination field whose name
    says destination/where/search, falling back to the first visible textbox.
    """
    visible = [control for control in controls if shown(control)]
    for control in visible:
        if str(control.get("role") or "").lower() in ("combobox", "searchbox"):
            return control.get("region")
    for control in visible:
        role = str(control.get("role") or "").lower()
        text = control_text(control)
        if role == "textbox" and any(
            hint in text for hint in ("destination", "where", "search", "location")
        ):
            return control.get("region")
    for control in visible:
        if str(control.get("role") or "").lower() == "textbox":
            return control.get("region")
    return None


def active_controls(controls: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """Controls in the active search form, in document order."""
    region = active_region(controls)
    if region is None:
        return []
    return [control for control in controls if control.get("region") == region]


def date_texts(control: dict[str, Any]) -> tuple[str | None, str | None]:
    """Read one date control's check-in/check-out text.

    An unset side still says ``Check-in date`` or ``Check-out date``; that is
    an empty value, not a retained date. A hidden lookalike control never counts
    because the caller only passes controls from the active form region.
    """
    name = str(control.get("name") or "")
    parts = re.split(r"\s+[—–]\s+", name, maxsplit=1)
    if len(parts) != 2:
        return None, None
    left, right = parts
    left = re.sub(r"^select dates\s*", "", left, flags=re.IGNORECASE).strip()
    right = right.strip()
    if "check-in date" in left.lower() or not re.search(r"\d", left):
        left = ""
    if "check-out date" in right.lower() or not re.search(r"\d", right):
        right = ""
    return left or None, right or None


DATE_TEXT = re.compile(r"\b([A-Z][a-z]{2})\w*\s+(\d{1,2})\b")


def looks_like_date(value: Any) -> bool:
    return DATE_TEXT.search(str(value or "")) is not None


def form_state(
    controls: list[dict[str, Any]], surface: str = "", url: str = ""
) -> dict[str, Any]:
    """Summarize the active search form from delivered control previews.

    `state_observe.controls` is the generic evidence layer; action names alone
    can mix a stale hidden form with the form that is actually on screen. Dates
    come either from one combined `check-in — check-out` control or from two
    separate date controls in document order.
    """
    state: dict[str, Any] = {
        "check_in": None,
        "check_out": None,
        "guests": False,
        "destination": None,
    }
    split_dates: list[str] = []
    for control in active_controls(controls):
        if not shown(control):
            continue
        low = str(control.get("name") or "").lower()
        role = str(control.get("role") or "").lower()
        if role in ("combobox", "searchbox", "textbox") and not state["destination"]:
            state["destination"] = control.get("value")
        check_in, check_out = date_texts(control)
        if check_in and not state["check_in"]:
            state["check_in"] = check_in
        if check_out and not state["check_out"]:
            state["check_out"] = check_out
        if not check_in and not check_out and role in ("textbox", "combobox"):
            value = control.get("value")
            if ("date" in low or looks_like_date(value)) and looks_like_date(value):
                if value not in split_dates:
                    split_dates.append(str(value))
        if "traveler" in low or "traveller" in low or "guest" in low:
            if re.search(r"\b2\s+(adult|guest)", low):
                state["guests"] = True
    if not state["check_in"] and len(split_dates) >= 1:
        state["check_in"] = split_dates[0]
    if not state["check_out"] and len(split_dates) >= 2:
        state["check_out"] = split_dates[1]
    if not state["guests"] and re.search(r"\b2\s+adults?\b", surface.lower()):
        state["guests"] = True
    if not state["guests"]:
        adults = re.search(r"[?&]adult=(\d+)", url)
        if adults is not None and adults.group(1) == "2":
            state["guests"] = True
    return state


def sort_state(
    snapshot: dict[str, Any], controls: list[dict[str, Any]]
) -> str | None:
    """Read the delivered sort state from controls and visible actions.

    A task that asks for price order must prove it from the page, not from the
    reported card order. The check looks for a sort control whose text names
    price ascending; a missing or unrelated sort stays `None`.
    """
    texts = [
        text
        for control in controls
        for text in (control.get("name"), control.get("value"))
    ]
    texts.extend(action.get("name") for action in snapshot.get("actions", []))
    for text in texts:
        low = str(text or "").lower()
        if "sort" not in low:
            continue
        if "price" in low and any(
            hint in low
            for hint in ("lowest", "ascending", "low to high", "price (lowest")
        ):
            return "price_asc"
    return None


def matches_requested_date(text: str | None, iso: str) -> bool:
    """Whether a delivered date says the requested month and day."""
    if not text:
        return False
    match = DATE_TEXT.search(text)
    if match is None:
        return False
    try:
        requested = time.strptime(iso, "%Y-%m-%d")
    except ValueError:
        return False
    month = time.strftime("%b", requested)
    return match.group(1) == month and int(match.group(2)) == requested.tm_mday


# Booking currently routes a place selection to its own date-filtered landing
# page (`/city/...`, `/district/...`, `/landmark/...`) instead of
# `/searchresults`. Those pages carry the same dates and priced property cards,
# so they count as the result surface for these tasks. Hotel detail pages do
# not: they are a single property, not a result set.
RESULT_PAGE_MARKERS = (
    "searchresults",
    "/hotels/",
    "/hotels/list",
    "/city/",
    "/district/",
    "/landmark/",
)


def results_ready(
    client: Client, snapshot: dict[str, Any], task: dict[str, Any]
) -> str | None:
    """Gate for accepting an answer. Returns None when the page is valid.

    The gate reads the delivered control previews, so a stale hidden date
    control cannot stand in for the visible one. It also requires the dates the
    task asked for; presence alone is not enough.
    """
    url = str(snapshot.get("url") or "")
    if not any(marker in url for marker in RESULT_PAGE_MARKERS):
        return "answer rejected: this is not a search-results page"
    observed = client.tool("state_observe", {"cap": 32, "refresh": False})
    form = form_state(
        observed.get("controls") or [],
        observed.get("surface") or "",
        url,
    )
    if not form["check_in"] or not form["check_out"]:
        return "answer rejected: the visible date control does not show both dates"
    if not matches_requested_date(form["check_in"], task["checkin"]):
        return (
            "answer rejected: the visible check-in is "
            f"{form['check_in']!r}, not {task['checkin']}"
        )
    if not matches_requested_date(form["check_out"], task["checkout"]):
        return (
            "answer rejected: the visible check-out is "
            f"{form['check_out']!r}, not {task['checkout']}"
        )
    district = str(task["destination"]).split(",", 1)[0].strip().lower()
    where = " ".join(
        str(part or "") for part in (form["destination"], url)
    ).lower()
    if district and district not in where:
        return f"answer rejected: the active search form does not show {district!r}"
    if task.get("sort") and sort_state(snapshot, observed.get("controls") or []) != task["sort"]:
        return "answer rejected: the results are not sorted by lowest price"
    if len(priced_rows(observed)) < 3:
        return "answer rejected: fewer than three priced properties are visible"
    return None


def page_view(client: Client, snapshot: dict[str, Any]) -> dict[str, Any]:
    """Build the bundle oracle's `page` object from the final observation.

    This mirrors the shapes in docs/live/tasks/README.md. It is used after the
    attempt, never inside the agent prompt. Dates come from the active control,
    so the oracle cannot accept a stale hidden value.
    """
    observed = client.tool("state_observe", {"cap": 32, "refresh": False})
    cards = priced_rows(observed)
    form = form_state(
        observed.get("controls") or [],
        observed.get("surface") or "",
        str(snapshot.get("url") or ""),
    )
    return {
        "location": snapshot.get("url"),
        "dates": {
            "check_in": form["check_in"],
            "check_out": form["check_out"],
        },
        "guests": 2 if form["guests"] else None,
        "sort": sort_state(snapshot, observed.get("controls") or []),
        "cards": cards,
    }


DATE_CELL = re.compile(
    r'click (?:checkbox|option|gridcell) "([^"]+)"', re.IGNORECASE
)


def collapse_set_dates(
    surface: str, controls: list[dict[str, Any]], task: dict[str, Any]
) -> tuple[str, int]:
    """Hide day-cell actions when both requested dates are already visible.

    An open picker keeps dozens of day checkboxes in the surface after the
    dates are set. They consume the action budget and invite the model to
    re-click a date that is already correct. The control remains; only the
    redundant grid lines go.
    """
    form = form_state(controls)
    if not (
        form["check_in"]
        and form["check_out"]
        and matches_requested_date(form["check_in"], task["checkin"])
        and matches_requested_date(form["check_out"], task["checkout"])
    ):
        return surface, 0
    kept: list[str] = []
    hidden = 0
    for line in surface.splitlines():
        match = DATE_CELL.search(line)
        if match is not None and DATE_TEXT.search(match.group(1)):
            hidden += 1
            continue
        kept.append(line)
    if hidden == 0:
        return surface, 0
    return "\n".join(kept), hidden


def result_status(
    snapshot: dict[str, Any],
    controls: list[dict[str, Any]],
    task: dict[str, Any],
) -> str | None:
    """Summarize whether the current result page satisfies the request.

    It repeats only visible evidence (dates and sort) so an open calendar or a
    truncated action surface cannot make a ready page look incomplete. It never
    contains hotel names or prices.
    """
    url = str(snapshot.get("url") or "")
    if not any(marker in url for marker in RESULT_PAGE_MARKERS):
        return None
    form = form_state(controls)
    dates_ok = bool(
        form["check_in"]
        and form["check_out"]
        and matches_requested_date(form["check_in"], task["checkin"])
        and matches_requested_date(form["check_out"], task["checkout"])
    )
    parts = [f"dates={'set' if dates_ok else 'missing'}"]
    ready = dates_ok
    if task.get("sort"):
        sort = sort_state(snapshot, controls)
        parts.append(f"sort={sort or 'missing'}")
        ready = ready and sort == task["sort"]
    if ready:
        parts.append("READY: answer from the priced rows; do not search again")
    return "RESULT STATUS: " + "; ".join(parts)


def observation(
    client: Client,
    snapshot: dict[str, Any],
    extra: list[str] | None = None,
    cap: int = 32,
    expand_cap: int = 40,
    task: dict[str, Any] | None = None,
) -> str:
    """Build the model observation from the shared bounded delivery.

    The action surface comes from ``state_observe`` and, for the search form,
    ``state_expand``. This probe does not render action lines itself. The FORM,
    FIELDS, and CALENDAR lines are task guards for the spike, not a second
    delivery surface.
    """
    values = field_values(client, snapshot)
    observed = client.tool("state_observe", {"cap": cap, "refresh": False})
    lines = [
        f"URL: {snapshot.get('url')}",
        f"TITLE: {snapshot.get('title')}",
    ]
    regions = [
        f"{region['id']} {region['kind']} {region.get('name') or ''}".strip()
        for region in observed.get("regions", [])
        if region.get("name")
    ]
    if regions:
        lines.append("REGIONS: " + "; ".join(regions[:12]))
    if task is not None:
        status = result_status(snapshot, observed.get("controls") or [], task)
        if status:
            lines.append(status)
    lines.append("ACTIONS:")
    surface = observed.get("surface") or "(no actions captured)"
    if task is not None:
        surface, hidden_dates = collapse_set_dates(
            surface, observed.get("controls") or [], task
        )
        if hidden_dates:
            lines.append(
                f"CALENDAR: {hidden_dates} day cells hidden; dates already set"
            )
    lines.append(surface)
    omissions = observed.get("omissions") or []
    if omissions:
        lines.append(
            "OMITTED: "
            + "; ".join(
                f"{item.get('count')} {item.get('kind')}: {item.get('reason')}"
                for item in omissions[:8]
            )
        )
    region = form_region(snapshot)
    if region is not None and expand_cap > 0:
        try:
            expanded = client.tool("state_expand", {"region": region, "cap": expand_cap})
        except SystemExit:
            expanded = {}
        if expanded.get("surface"):
            expanded_surface = expanded["surface"]
            if task is not None:
                expanded_surface, hidden_dates = collapse_set_dates(
                    expanded_surface, observed.get("controls") or [], task
                )
                if hidden_dates:
                    lines.append(
                        f"CALENDAR: {hidden_dates} day cells hidden in the "
                        "expanded form; dates already set"
                    )
            lines.append(f"EXPANDED REGION {region}:")
            lines.append(expanded_surface)
    if (
        task is not None
        and task.get("sort")
        and any(
            marker in str(snapshot.get("url") or "")
            for marker in RESULT_PAGE_MARKERS
        )
    ):
        try:
            sort_view = client.tool(
                "state_expand", {"query": "Sort by", "cap": 10}
            )
        except SystemExit:
            sort_view = {}
        if sort_view.get("surface"):
            lines.append("SORT CONTROLS:")
            lines.append(sort_view["surface"])
    if values:
        lines.append("FIELDS: " + "; ".join(f"{value!r}" for value in values.values()))
    data = observed.get("data") or []
    if data:
        lines.append("DATA:")
        for item in data:
            label = item.get("label") or ""
            lines.append(
                f"- e{item.get('entity')} r{item.get('region')} {label}: {item.get('text')}"
            )
    controls = observed.get("controls") or []
    if controls:
        lines.append("CONTROLS:")
        for item in controls:
            flags = []
            if item.get("value"):
                flags.append(f"value={item['value']!r}")
            if item.get("expanded") is not None:
                flags.append(f"expanded={item['expanded']}")
            if item.get("selected") is not None:
                flags.append(f"selected={item['selected']}")
            if item.get("disabled") is not None:
                flags.append(f"disabled={item['disabled']}")
            if item.get("visibility"):
                flags.append(f"visibility={item['visibility']}")
            lines.append(
                f"- e{item.get('entity')} r{item.get('region')} "
                f"{item.get('role')} {item.get('name')!r} {' '.join(flags)}"
            )
    if extra:
        lines.extend(extra)
    return "\n".join(lines)


def form_region(snapshot: dict[str, Any]) -> int | None:
    """Region holding the first fill or select control.

    This is a structural choice, not a site keyword match: the search form is
    the region whose controls accept typed values. A form region is the
    fallback when the capture reports no fill action.
    """
    for action in snapshot.get("actions", []):
        if action.get("kind") not in ("fill", "select"):
            continue
        entity_id = action.get("entity")
        for entity in snapshot.get("entities", []):
            if entity.get("id") == entity_id:
                return entity.get("region")
    for region in snapshot.get("regions", []):
        if region.get("kind") == "form":
            return region.get("id")
    return None


def resolve_action(
    snapshot: dict[str, Any],
    decision: dict[str, Any],
    visible_ids: set[int],
) -> dict[str, Any] | None:
    """Resolve a decision against the current observation.

    Ids expire when the page re-renders between the observation and the action.
    A role+name decision is resolved against the current snapshot instead.
    """
    action_id = decision.get("action")
    if action_id is not None:
        if action_id not in visible_ids:
            return None
        for action in snapshot.get("actions", []):
            if action["id"] == action_id:
                return action
    name = str(decision.get("name") or "").strip().lower()
    if not name:
        return None
    role = str(decision.get("role") or "").strip().lower()
    kind = str(decision.get("kind") or "").strip().lower()

    def filter_actions(candidates: list[dict[str, Any]]) -> list[dict[str, Any]]:
        if role:
            candidates = [a for a in candidates if str(a.get("role") or "").lower() == role]
        if kind:
            candidates = [a for a in candidates if str(a.get("kind") or "").lower() == kind]
        return candidates

    exact = filter_actions(
        [
            a
            for a in snapshot.get("actions", [])
            if a["id"] in visible_ids
            and str(a.get("name") or "").strip().lower() == name
        ]
    )
    if len(exact) == 1:
        return exact[0]
    partial = filter_actions(
        [
            a
            for a in snapshot.get("actions", [])
            if a["id"] in visible_ids
            and name in str(a.get("name") or "").strip().lower()
        ]
    )
    return partial[0] if len(partial) == 1 else None


def extract_json(text: str) -> dict[str, Any] | None:
    depth = 0
    start = None
    for index, char in enumerate(text):
        if char == "{":
            if depth == 0:
                start = index
            depth += 1
        elif char == "}" and depth:
            depth -= 1
            if depth == 0 and start is not None:
                try:
                    value = json.loads(text[start : index + 1])
                except json.JSONDecodeError:
                    start = None
                    continue
                if isinstance(value, dict) and "decision" in value:
                    return value
                start = None
    return None


def ask(
    workspace: Path,
    session: str | None,
    prompt: str,
    timeout: int,
    agent: str = "decide",
) -> tuple[dict[str, Any], str | None]:
    command = [
        "opencode",
        "run",
        "--archived",
        "--format",
        "json",
        "--model",
        MODEL,
        "--agent",
        agent,
    ]
    if session:
        command += ["--session", session]
    command.append(prompt)
    env = base.os.environ.copy()
    env["PWD"] = str(workspace)
    completed = subprocess.run(
        command,
        cwd=workspace,
        env=env,
        capture_output=True,
        text=True,
        timeout=timeout,
        check=False,
    )
    parsed = base.parse_events(completed.stdout)
    return parsed, parsed.get("session_id")


def token_total(parsed: dict[str, Any]) -> int:
    tokens = parsed.get("tokens", {})
    return sum(int(tokens.get(name, 0)) for name in ("input", "output", "reasoning"))


def make_plan(workspace: Path, task: dict[str, Any]) -> tuple[list[str], int]:
    prompt = (
        f"Task: {task['goal']}\n\n"
        "Decompose the task into 2-6 concrete evidence/coverage subgoals that "
        "must be true before an answer is accepted. Do not use outside "
        "knowledge. Return exactly one JSON object: "
        '{"decision":"plan","items":["...","..."]}.'
    )
    parsed, _ = ask(workspace, None, prompt, 90, agent="verify")
    value = extract_json("\n".join(parsed["texts"]))
    if value is None:
        return [], token_total(parsed)
    items = value.get("items")
    if not isinstance(items, list):
        return [], token_total(parsed)
    return (
        [str(item).strip() for item in items if str(item).strip()],
        token_total(parsed),
    )


def verify_answer(
    workspace: Path,
    task: dict[str, Any],
    observation_text: str,
    answer: dict[str, Any],
    plan: list[str] | None = None,
) -> tuple[dict[str, Any] | None, int]:
    plan_text = "\n".join(f"- {item}" for item in (plan or [])) or "(none)"
    prompt = (
        f"Task: {task['goal']}\n\n"
        "Coverage plan:\n"
        f"{plan_text}\n\n"
        "Observation:\n"
        f"{observation_text}\n\n"
        "Proposed answer:\n"
        f"{json.dumps(answer)}\n\n"
        "Verify only against the observation. Every plan item must be covered "
        "and the answer must be supported. Return JSON."
    )
    parsed, _ = ask(workspace, None, prompt, 90, agent="verify")
    return extract_json("\n".join(parsed["texts"])), token_total(parsed)


def fingerprint(snapshot: dict[str, Any]) -> tuple[Any, ...]:
    return (
        snapshot.get("url"),
        tuple(
            sorted(
                (action["kind"], action["role"], action["name"])
                for action in snapshot.get("actions", [])
            )
        ),
    )


def dismiss_overlays(
    client: Client, snapshot: dict[str, Any], remaining: int
) -> tuple[dict[str, Any], int]:
    """Close stacked dialogs, skipping any control the surface cannot click."""
    preferences = (
        "close sheet",
        "dismiss sign-in",
        "decline",
        "reject",
        "no thanks",
        "not now",
        "accept",
    )
    clicks = 0
    failed: set[int] = set()
    while clicks < min(6, remaining):
        candidates: list[tuple[int, dict[str, Any]]] = []
        for action in snapshot.get("actions", []):
            name = str(action.get("name") or "").lower()
            if action["kind"] != "click" or action["id"] in failed:
                continue
            if "accept all" in name:
                continue
            for index, word in enumerate(preferences):
                if word in name:
                    candidates.append((index, action))
                    break
        if not candidates:
            break
        candidates.sort(key=lambda item: item[0])
        action = candidates[0][1]
        try:
            result = client.tool(
                "state_act",
                {"state_id": snapshot["state_id"], "action_id": action["id"]},
            )
        except SystemExit:
            failed.add(action["id"])
            continue
        clicks += 1
        time.sleep(0.8)
        updated = result.get("next") or client.tool("state_snapshot", {})
        if updated.get("state_id") == snapshot.get("state_id"):
            failed.add(action["id"])
        snapshot = updated
    return snapshot, clicks


def settle(
    client: Client,
    snapshot: dict[str, Any],
    before_url: str | None,
    nav_expected: bool,
) -> dict[str, Any]:
    """Give a navigation or a widget update a chance to reach the next snapshot."""
    time.sleep(1.2)
    latest = client.tool("state_snapshot", {})
    if not nav_expected:
        return latest
    deadline = time.time() + 8
    while time.time() < deadline and latest.get("url") == before_url:
        time.sleep(1.0)
        latest = client.tool("state_snapshot", {})
    # A result page renders its cards asynchronously. Give the priced entities
    # a moment before the observation is built, so the model does not read an
    # empty card list and click Search again.
    if any(marker in str(latest.get("url") or "") for marker in RESULT_PAGE_MARKERS):
        time.sleep(2.5)
        latest = client.tool("state_snapshot", {})
    return latest


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--task", choices=sorted(TASKS), default="B1")
    parser.add_argument("--max-actions", type=int, default=1000)
    parser.add_argument(
        "--observe-cap",
        type=int,
        default=32,
        help="action lines in the per-turn observation; use expand for more",
    )
    parser.add_argument(
        "--expand-cap",
        type=int,
        default=40,
        help="auto-expand the form region with this cap; 0 disables it",
    )
    parser.add_argument("--max-seconds", type=int, default=240)
    parser.add_argument(
        "--verify-answer",
        action="store_true",
        help="run an independent verifier before accepting an answer",
    )
    parser.add_argument(
        "--delegate-plan",
        action="store_true",
        help="ask the verifier to own the coverage plan and re-inject it",
    )
    parser.add_argument("--token-budget", type=int, default=10_000_000)
    parser.add_argument(
        "--consent-seed",
        type=Path,
        help=(
            "JSON cookie seed applied to the fresh state browser before the "
            "first navigation. The same file is the record of the consent "
            "state used by the paired browse profile."
        ),
    )
    parser.add_argument("--out", type=Path, default=Path("/tmp/structured-probe.json"))
    args = parser.parse_args()
    task = TASKS[args.task]
    workspace = ROOT / f"bs-structured-{args.task}"
    write_workspace(workspace)

    tokens = 0
    coverage_plan: list[str] = []
    plan_tokens = 0
    if args.delegate_plan:
        coverage_plan, plan_tokens = make_plan(workspace, task)
        tokens += plan_tokens

    if args.consent_seed is not None:
        base.os.environ["BROWSER_STATE_COOKIE_SEED"] = str(args.consent_seed)
    client = Client("decision")
    started = time.time()
    actions = 0
    session: str | None = None
    turns: list[dict[str, Any]] = []
    extra_lines: list[str] = []
    no_effect_action: int | None = None
    snapshot: dict[str, Any] | None = None
    error = None
    try:
        snapshot = client.tool("state_navigate", {"url": task["root"]})
        time.sleep(5)
        snapshot = client.tool("state_snapshot", {})
        root = str(task["root"]).rstrip("/")
        reached = str(snapshot.get("url") or "")
        if reached.split("?", 1)[0].rstrip("/") == root and "?" in reached:
            # A fresh profile can land on a session-challenge URL. The same
            # root after the challenge cookie is set is the page the task
            # starts from; this is a reload, not a search URL.
            snapshot = client.tool("state_navigate", {"url": task["root"]})
            time.sleep(5)
            snapshot = client.tool("state_snapshot", {})
        snapshot, dismissed = dismiss_overlays(
            client, snapshot, max(0, args.max_actions - actions)
        )
        actions += dismissed
        answer = None
        for turn in range(1, 41):
            elapsed = time.time() - started
            if elapsed > args.max_seconds:
                error = "timeout"
                break
            if actions >= args.max_actions:
                error = "action_limit"
                break
            if tokens > args.token_budget:
                error = "token_budget"
                break
            prompt = (
                f"Task: {task['goal']}\n"
                f"Check-in {task['checkin']}, check-out {task['checkout']}, 2 adults.\n"
                f"Turn {turn}; actions used {actions}/{args.max_actions}; "
                f"{max(0, args.max_actions - actions)} actions remain; "
                f"elapsed {int(elapsed)}s.\n"
                "Reply with exactly one JSON decision.\n"
            )
            if error:
                prompt += f"Previous action failed: {error}\n"
            observation_text = observation(
                client,
                snapshot,
                extra_lines,
                args.observe_cap,
                args.expand_cap,
                task,
            )
            extra_lines = []
            visible_ids = {
                int(match.group(1))
                for match in re.finditer(r"^#(\d+) ", observation_text, re.MULTILINE)
            }
            if coverage_plan:
                prompt += "\nCoverage plan (verifier-owned):\n" + "\n".join(
                    f"- {item}" for item in coverage_plan
                ) + "\n"
            prompt += "\nObservation:\n" + observation_text
            parsed, session_id = ask(workspace, session, prompt, 90)
            session = session or session_id
            tokens += (
                parsed["tokens"]["input"]
                + parsed["tokens"]["output"]
                + parsed["tokens"]["reasoning"]
            )
            text = "\n".join(parsed["texts"])
            decision = extract_json(text)
            turns.append(
                {
                    "turn": turn,
                    "prompt": prompt[-4000:],
                    "prompt_chars": len(prompt),
                    "observation_chars": len(observation_text),
                    "decision": decision,
                    "text": text[-500:],
                    "tokens": tokens,
                    "turn_tokens": parsed["tokens"],
                    "actions": actions,
                }
            )
            if decision is None:
                error = "decision_not_json"
                continue
            kind = decision.get("decision")
            if kind == "answer":
                # The local gate reads the visible control surface before an
                # answer can be accepted, so a lost date cannot pass on a
                # stale hidden control. The optional verifier then checks that
                # the reported properties actually support the answer.
                rejected = results_ready(client, snapshot, task)
                turns[-1]["gate"] = rejected
                if rejected:
                    error = rejected
                    continue
                if args.verify_answer:
                    verdict, verify_tokens = verify_answer(
                        workspace, task, observation_text, decision, coverage_plan
                    )
                    tokens += verify_tokens
                    turns[-1]["verifier"] = verdict
                    turns[-1]["verifier_tokens"] = verify_tokens
                    if verdict is None:
                        error = "verifier returned no JSON; answer not accepted"
                        continue
                    if not verdict.get("valid"):
                        error = "verifier: " + str(
                            verdict.get("missing") or "answer is not supported"
                        )
                        continue
                answer = decision
                error = None
                break
            if kind == "give_up":
                error = "give_up: " + str(decision.get("reason"))
                break
            if kind in ("entities", "expand"):
                try:
                    if kind == "entities":
                        request = {
                            key: decision[key]
                            for key in ("region", "query", "entity_ids", "include_fields", "cap")
                            if key in decision
                        }
                        result = client.tool("state_entities", request)
                        extra_lines = ["DATA VIEW:"]
                        for entity in result.get("entities", []):
                            facts = entity.get("facts", {})
                            def fact(name: str) -> str:
                                value = facts.get(name) or {}
                                return str(value.get("value") or "")
                            text = fact("cells") or fact("text") or fact("price") or fact("prices")
                            extra_lines.append(
                                f"- e{entity.get('id')} r{entity.get('region')} "
                                f"{entity.get('label') or ''}: {text}"
                            )
                    else:
                        request = {
                            key: decision[key]
                            for key in ("region", "query", "cursor", "cap")
                            if key in decision
                        }
                        result = client.tool("state_expand", request)
                        extra_lines = ["EXPANDED VIEW:", result.get("surface") or ""]
                    error = None
                except SystemExit as exc:
                    error = f"{kind} failed: {exc}"
                continue
            if kind != "act":
                error = "unknown_decision"
                continue
            action = resolve_action(snapshot, decision, visible_ids)
            if action is None and decision.get("action") is not None:
                error = (
                    f"action {decision.get('action')} is not in the current observation; "
                    "expand the region or choose a listed action"
                )
                continue
            if action is not None and no_effect_action == action["id"]:
                error = (
                    f"action {action['id']} produced no visible change; "
                    "choose a different action or answer/give_up"
                )
                no_effect_action = None
                continue
            if action is None:
                label = decision.get("name") or decision.get("action")
                error = f"action {label!r} is not in the current observation"
                continue
            action_id = action["id"]
            if action["kind"] == "fill" and decision.get("value") is None:
                error = f"action {action_id} is fill and needs a value"
                continue
            request = {
                "state_id": snapshot["state_id"],
                "action_id": action_id,
            }
            if action["kind"] == "fill":
                request["value"] = str(decision.get("value") or "")
            actions += 1
            before = fingerprint(snapshot)
            before_url = snapshot.get("url")
            turns[-1]["action"] = {
                key: action.get(key)
                for key in ("id", "kind", "role", "name", "region", "entity")
            }
            try:
                result = client.tool("state_act", request)
                turns[-1]["result"] = {
                    "dispatch": result.get("dispatch"),
                    "effect": result.get("effect"),
                    "detail": result.get("detail"),
                    "url": (result.get("next") or {}).get("url"),
                }
            except SystemExit as exc:
                message = str(exc)
                if "point is covered" in message:
                    # Nothing was dispatched. Dismiss whatever is on top and
                    # let the next turn retry the same decision.
                    actions -= 1
                    snapshot, dismissed = dismiss_overlays(
                        client, snapshot, max(0, args.max_actions - actions)
                    )
                    actions += dismissed
                    error = (
                        f"action {action_id} was covered; dismissed {dismissed} "
                        "dialog control(s), retry the same decision"
                    )
                    continue
                error = f"action {action_id} failed: {message}"
                snapshot = client.tool("state_snapshot", {})
                continue
            name = str(action.get("name") or "").lower()
            nav_expected = action.get("role") in ("option", "link") or "search" in name
            snapshot = settle(
                client,
                result.get("next") or snapshot,
                before_url,
                nav_expected,
            )
            if action["kind"] == "click" and fingerprint(snapshot) == before:
                no_effect_action = action_id
                error = (
                    f"action {action_id} produced no visible change; "
                    "choose a different action or answer"
                )
            else:
                no_effect_action = None
                error = None
        if answer is None and error is None:
            error = "turn_limit"
        result = {
            "task": args.task,
            "answer": answer if "answer" in locals() else None,
            "coverage_plan": coverage_plan,
            "plan_tokens": plan_tokens,
            "error": error,
            "actions": actions,
            "tokens": tokens,
            "elapsed_ms": int((time.time() - started) * 1000),
            "reached_url": snapshot.get("url") if snapshot else None,
            "consent_seed": str(args.consent_seed) if args.consent_seed else None,
            "page": page_view(client, snapshot) if snapshot else None,
            "turns": turns,
        }
        args.out.write_text(json.dumps(result, indent=1))
        print(
            json.dumps(
                {key: result[key] for key in ("task", "answer", "error", "actions", "tokens", "elapsed_ms", "reached_url")},
                indent=1,
            )
        )
        return 0
    finally:
        client.close()


if __name__ == "__main__":
    raise SystemExit(main())
