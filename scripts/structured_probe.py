#!/usr/bin/env python3
"""Structured-decision probe for the live search flow.

This is an operator spike for #41, not the measured runner. It owns the browser
through `state-harness`, gives the model one compact observation per turn, and
executes exactly one JSON decision. The model has no tools, so it cannot pick a
stale action id or call `state_read` without an argument.

Usage:
    python3 scripts/structured_probe.py [--task B1] [--max-actions 12]
        [--max-seconds 300] [--token-budget 200000]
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
- Click Search only after both dates are chosen, and only on the Search in the
  same region as the destination and date controls. The page repeats control
  names in other sections; the region tag (`r2`, `r4`) tells them apart.
- Booking may route a district or landmark selection to `/district/...` or
  `/landmark/...` instead of `/searchresults`. That page is the result surface
  when it shows both dates and three or more priced properties: answer there.
- Do not change language, currency, filters, or sort unless the task asks.
- Never repeat an action that changed nothing; use the new observation.

The FORM line is authoritative. You may answer only when FORM reports both
check-in and check-out set, the URL is a search-results, district, or landmark
results page, and PRICED ENTITIES lists at least three properties. Otherwise
keep acting: set the missing field, then click Search. An answer before that is
rejected."""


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


def fact_text(fact: Any) -> str | None:
    if isinstance(fact, dict) and fact.get("kind") == "text":
        value = str(fact.get("value") or "").strip()
        return value or None
    return None


def read_cards(client: Client, snapshot: dict[str, Any], limit: int = 120) -> list[str]:
    rows: list[str] = []
    checked = 0
    for entity in snapshot.get("entities", []):
        if checked >= limit or len(rows) >= 20:
            break
        if not entity.get("actions"):
            continue
        checked += 1
        try:
            detail = client.tool("state_read", {"entity_id": entity["id"]})
        except SystemExit:
            continue
        facts = detail.get("facts", {})
        price = fact_text(facts.get("price")) or fact_text(facts.get("prices"))
        label = (entity.get("label") or "").strip()
        if price and label:
            rows.append(f"- {label} | price {price}")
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


def wanted(action: dict[str, Any], words: list[str]) -> bool:
    name = str(action.get("name") or "").strip()
    low = name.lower()
    role = str(action.get("role") or "")
    if role == "option":
        return True
    if role in ("checkbox", "radio") and re.search(r"\b(19|20)\d\d\b", name):
        return True
    if any(word in low for word in ("close", "dismiss", "accept", "decline", "consent", "cookie")):
        return True
    if any(
        word in low
        for word in (
            "destination",
            "where to",
            "search in your own words",
            "check-in",
            "check-in date",
            "check out",
            "check-out",
            "select date",
            "dates",
        )
    ):
        return True
    if any(word in low for word in ("traveler", "traveller", "guest", "room", "adult")):
        return True
    if low == "search":
        return True
    return False


def form_state(snapshot: dict[str, Any]) -> dict[str, Any]:
    """Summarize the search form from action names alone.

    Booking renders more than one date control (hero, sticky header, district
    form). A hidden or secondary control can still say ``Check-in date`` after
    the visible one is set, so a field counts as set when any control shows a
    date.
    """
    state: dict[str, Any] = {"check_in": False, "check_out": False, "guests": False}
    for action in snapshot.get("actions", []):
        name = str(action.get("name") or "")
        low = name.lower()
        if "—" in name or " – " in name:
            left, right = re.split(r"\s+[—–]\s+", name, maxsplit=1)
            state["check_in"] = state["check_in"] or (
                bool(re.search(r"\d", left)) and "check-in date" not in left.lower()
            )
            state["check_out"] = state["check_out"] or (
                bool(re.search(r"\d", right)) and "check-out date" not in right.lower()
            )
        if "traveler" in low or "traveller" in low or "guest" in low:
            if re.search(r"\b2\s+(adult|guest)", low):
                state["guests"] = True
    return state


# Booking currently routes a district or landmark selection to its own
# date-filtered result page (`/district/...`, `/landmark/...`) instead of
# `/searchresults`. The page carries the same dates and priced property cards,
# so it counts as the result surface for this task. Hotel detail pages do not:
# they are a single property, not a result set.
RESULT_PAGE_MARKERS = ("searchresults", "/hotels/list", "/district/", "/landmark/")


def results_ready(client: Client, snapshot: dict[str, Any]) -> str | None:
    """Gate for accepting an answer. Returns None when the page is valid."""
    url = str(snapshot.get("url") or "")
    if not any(marker in url for marker in RESULT_PAGE_MARKERS):
        return "answer rejected: this is not a search-results page"
    form = form_state(snapshot)
    if not form["check_in"] or not form["check_out"]:
        return "answer rejected: check-in/check-out are not set in the form"
    if len(read_cards(client, snapshot)) < 3:
        return "answer rejected: fewer than three priced properties are visible"
    return None


def page_view(client: Client, snapshot: dict[str, Any]) -> dict[str, Any]:
    """Build the bundle oracle's `page` object from the final observation.

    This mirrors the shapes in docs/live/tasks/README.md. It is used after the
    attempt, never inside the agent prompt.
    """
    cards = []
    for line in read_cards(client, snapshot):
        text = line[2:] if line.startswith("- ") else line
        name, _, price = text.partition(" | price ")
        name = name.strip()
        price = price.strip()
        if name and price:
            cards.append({"name": name, "price": price})
    dates = {"check_in": None, "check_out": None}
    for action in snapshot.get("actions", []):
        name = str(action.get("name") or "")
        if "—" not in name and " – " not in name:
            continue
        left, right = re.split(r"\s+[—–]\s+", name, maxsplit=1)
        if re.search(r"\d", left) and "check-in date" not in left.lower():
            dates["check_in"] = re.sub(
                r"^select dates\s*", "", left, flags=re.IGNORECASE
            ).strip()
            dates["check_out"] = right.strip()
            break
    form = form_state(snapshot)
    return {
        "location": snapshot.get("url"),
        "dates": dates,
        "guests": 2 if form["guests"] else None,
        "cards": cards,
    }


def observation(client: Client, snapshot: dict[str, Any], destination: str) -> str:
    words = [word.lower() for word in re.split(r"[,\s]+", destination) if len(word) > 2]
    values = field_values(client, snapshot)
    lines = [
        f"URL: {snapshot.get('url')}",
        f"TITLE: {snapshot.get('title')}",
    ]
    regions = [
        f"{region['id']} {region['kind']} {region.get('name') or ''}".strip()
        for region in snapshot.get("regions", [])
        if region.get("name")
    ]
    if regions:
        lines.append("REGIONS: " + "; ".join(regions[:12]))
    entity_region = {
        entity["id"]: entity.get("region") for entity in snapshot.get("entities", [])
    }
    region_names = {
        region["id"]: (region.get("name") or region.get("kind") or "")
        for region in snapshot.get("regions", [])
    }
    form = form_state(snapshot)
    dates_complete = form["check_in"] and form["check_out"]
    shown = []
    seen_fill = set()
    for action in snapshot.get("actions", []):
        name = str(action.get("name") or "").strip()
        role = str(action.get("role") or "")
        if not name or name.lower().startswith("save "):
            continue
        if (
            dates_complete
            and role in ("checkbox", "radio")
            and re.search(r"\b(19|20)\d\d\b", name)
        ):
            # Both dates are set; the remaining calendar cells can only undo
            # them, and they crowd out the Search control.
            continue
        if not wanted(action, words):
            continue
        value = values.get(action["id"], "").lower()
        if action["kind"] == "fill" and any(word in value for word in words):
            continue
        key = (action["kind"], role, name) if action["kind"] == "fill" else None
        if key is not None:
            if key in seen_fill:
                continue
            seen_fill.add(key)
        shown.append(action)
    lines.append(f"ACTIONS ({len(shown)} of {len(snapshot.get('actions', []))}):")
    for action in shown[:120]:
        value = values.get(action["id"])
        suffix = f" value={value!r}" if value else ""
        region = entity_region.get(action.get("entity"))
        section = (region_names.get(region) or "")[:40]
        lines.append(
            f"#{action['id']} r{region} {action['kind']} {action['role']} "
            f"{action['name']!r}{suffix}" + (f" [{section}]" if section else "")
        )
    if len(shown) > 120:
        lines.append(f"... {len(shown) - 120} more actions")
    if values:
        lines.append("FIELDS: " + "; ".join(f"{value!r}" for value in values.values()))
    form = form_state(snapshot)
    lines.append(
        "FORM: "
        f"check-in={'set' if form['check_in'] else 'unset'}, "
        f"check-out={'set' if form['check_out'] else 'unset'}, "
        f"guests={'2 adults' if form['guests'] else 'not confirmed'}"
    )
    if dates_complete:
        lines.append(
            "CALENDAR: both dates are set; if priced properties are listed, "
            "answer, otherwise click Search"
        )
    elif any(
        action["role"] == "checkbox"
        and re.search(r"\b(19|20)\d\d\b", str(action.get("name") or ""))
        for action in snapshot.get("actions", [])
    ):
        lines.append("CALENDAR: open; pick a day cell, do not click the date control again")
    else:
        lines.append("CALENDAR: closed")
    cards = read_cards(client, snapshot)
    if len(cards) >= 3:
        lines.append("PRICED ENTITIES:")
        lines.extend(cards)
    url = str(snapshot.get("url") or "")
    if (
        len(cards) >= 3
        and dates_complete
        and any(marker in url for marker in RESULT_PAGE_MARKERS)
    ):
        lines.append(
            "READY: the answer gate is satisfied; reply with the three "
            "properties and their prices now."
        )
    return "\n".join(lines)


def resolve_action(
    snapshot: dict[str, Any], decision: dict[str, Any]
) -> dict[str, Any] | None:
    """Resolve a decision against the current observation.

    Ids expire when the page re-renders between the observation and the action.
    A role+name decision is resolved against the current snapshot instead.
    """
    action_id = decision.get("action")
    if action_id is not None:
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
            if str(a.get("name") or "").strip().lower() == name
        ]
    )
    if len(exact) == 1:
        return exact[0]
    partial = filter_actions(
        [
            a
            for a in snapshot.get("actions", [])
            if name in str(a.get("name") or "").strip().lower()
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


def ask(workspace: Path, session: str | None, prompt: str, timeout: int) -> tuple[dict[str, Any], str | None]:
    command = [
        "opencode",
        "run",
        "--archived",
        "--format",
        "json",
        "--model",
        MODEL,
        "--agent",
        "decide",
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
    parser.add_argument("--max-actions", type=int, default=12)
    parser.add_argument("--max-seconds", type=int, default=300)
    parser.add_argument("--token-budget", type=int, default=200_000)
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

    if args.consent_seed is not None:
        base.os.environ["BROWSER_STATE_COOKIE_SEED"] = str(args.consent_seed)
    client = Client("decision")
    started = time.time()
    tokens = 0
    actions = 0
    session: str | None = None
    turns: list[dict[str, Any]] = []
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
            prompt += "\nObservation:\n" + observation(
                client, snapshot, task["destination"]
            )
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
                    "decision": decision,
                    "text": text[-500:],
                    "tokens": tokens,
                    "actions": actions,
                }
            )
            if decision is None:
                error = "decision_not_json"
                continue
            kind = decision.get("decision")
            if kind == "answer":
                rejection = results_ready(client, snapshot)
                if rejection:
                    error = rejection
                    continue
                answer = decision
                break
            if kind == "give_up":
                error = "give_up: " + str(decision.get("reason"))
                break
            if kind != "act":
                error = "unknown_decision"
                continue
            action = resolve_action(snapshot, decision)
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
                error = (
                    f"action {action_id} produced no visible change; "
                    "do not choose it again"
                )
            else:
                error = None
        result = {
            "task": args.task,
            "answer": answer if "answer" in locals() else None,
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
        client.process.terminate()
        try:
            client.process.wait(timeout=10)
        except subprocess.TimeoutExpired:
            client.process.kill()


if __name__ == "__main__":
    raise SystemExit(main())
