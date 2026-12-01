#!/usr/bin/env python3
"""Ask the local OpenCode server for a bounded decision.

`jev-1.14` is a decision model: it ranks a fixed set of choices, scores ordered
levels, or returns a predicate probability. It never writes prose and never
executes an action. This client turns a saved compact surface into choice
candidates, asks for one pick, and prints the answer as JSON.

The request goes through the running OpenCode server
(`POST /api/experimental/generate/decisions`) so the server owns the credential
and the provider transport. The key is never read or printed here.

Examples:

    # Rank the actions in a saved state_observe result.
    python3 scripts/jev_decision.py \
        --surface /tmp/observe.json \
        --instructions "Pick the action that advances the hotel search."

    # Ask a predicate over the same evidence.
    python3 scripts/jev_decision.py \
        --surface /tmp/observe.json \
        --predicate "The page already shows hotel results with prices."

The output is one JSON object:

    {
      "model": "jev-1.14",
      "question": "pick",
      "type": "choice",
      "choice": "42",
      "probabilities": [{"value": "42", "probability": 0.91}, ...],
      "confidence": 0.91,
      "tokens": {"input": 1234, "output": 12},
      "cost": 0.0,
      "latency_ms": 812
    }
"""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
import time
from pathlib import Path
from typing import Any

DEFAULT_MODEL = "jev-1.14"
DEFAULT_PROVIDER = "opencode-go"
SURFACE_LINE = re.compile(r"^#(?P<id>\d+)\s+(?P<body>.*)$")


class DecisionError(RuntimeError):
    """The decision could not be requested or the answer was invalid."""


def action_candidates(surface: str) -> list[dict[str, str]]:
    """Turn action lines from a compact surface into unique choices.

    Each line has the form ``#12 e3 r1 click button "Search" ...``. Only the
    leading id is authoritative; the rest of the line is a description for the
    picker, not an instruction and not a selector.
    """
    candidates: list[dict[str, str]] = []
    seen: set[str] = set()
    for raw in surface.splitlines():
        line = raw.strip()
        match = SURFACE_LINE.match(line)
        if not match:
            continue
        value = match.group("id")
        if value in seen:
            continue
        seen.add(value)
        candidates.append({"value": value, "description": line[:400]})
    return candidates


def load_surface(path: Path) -> str:
    raw = path.read_text(encoding="utf-8")
    try:
        document = json.loads(raw)
    except json.JSONDecodeError:
        return raw
    if isinstance(document, dict):
        surface = document.get("surface")
        if isinstance(surface, str):
            return surface
    raise DecisionError(f"{path} is JSON but has no string 'surface' field")


def build_choice_request(
    model: str,
    provider: str,
    evidence: str,
    instructions: str,
    candidates: list[dict[str, str]],
    question: str = "pick",
) -> dict[str, Any]:
    if not candidates:
        raise DecisionError("no candidates to choose from")
    values = [candidate["value"] for candidate in candidates]
    if len(set(values)) != len(values):
        raise DecisionError("candidate values must be unique")
    if not instructions.strip():
        raise DecisionError("instructions must not be empty")
    return {
        "model": {"providerID": provider, "id": model},
        "input": [{"type": "text", "text": evidence}],
        "questions": [
            {
                "type": "choice",
                "name": question,
                "instructions": instructions,
                "choices": candidates,
            }
        ],
    }


def build_predicate_request(
    model: str,
    provider: str,
    evidence: str,
    instructions: str,
    question: str = "predicate",
) -> dict[str, Any]:
    if not instructions.strip():
        raise DecisionError("instructions must not be empty")
    return {
        "model": {"providerID": provider, "id": model},
        "input": [{"type": "text", "text": evidence}],
        "questions": [
            {
                "type": "predicate",
                "name": question,
                "instructions": instructions,
            }
        ],
    }


def call_server(request: dict[str, Any], timeout: int = 120) -> dict[str, Any]:
    """POST the request through the running OpenCode server.

    `opencode api` is used so the client does not need a credential and does not
    depend on the server's port or password.
    """
    completed = subprocess.run(
        [
            "opencode",
            "api",
            "POST",
            "/api/experimental/generate/decisions",
            "--data",
            json.dumps(request),
        ],
        capture_output=True,
        text=True,
        timeout=timeout,
        check=False,
    )
    body = completed.stdout.strip()
    payload: Any = None
    if body:
        try:
            payload = json.loads(body)
        except json.JSONDecodeError:
            payload = None
    if completed.returncode != 0:
        detail = payload if payload is not None else body or completed.stderr[-400:]
        raise DecisionError(
            f"decision request failed with exit {completed.returncode}: {detail}"
        )
    if not isinstance(payload, dict) or "data" not in payload:
        raise DecisionError(f"unexpected decision response: {body[:400]}")
    return payload["data"]


def answer_of(result: dict[str, Any], question: str) -> dict[str, Any]:
    answers = result.get("answers")
    if not isinstance(answers, list) or not answers:
        raise DecisionError("response has no answers")
    for answer in answers:
        if isinstance(answer, dict) and answer.get("name") == question:
            return answer
    raise DecisionError(f"response has no answer named {question!r}")


def choice_result(
    result: dict[str, Any],
    question: str,
    candidate_values: set[str],
    latency_ms: int,
) -> dict[str, Any]:
    answer = answer_of(result, question)
    if answer.get("type") == "error":
        raise DecisionError(
            "the model refused the question: "
            f"{answer.get('reason', 'error')}: {answer.get('message', '')}"
        )
    if answer.get("type") != "choice":
        raise DecisionError(f"expected a choice answer, got {answer.get('type')!r}")
    choice = answer.get("choice")
    if choice not in candidate_values:
        raise DecisionError(f"the model chose {choice!r}, which is not a candidate")
    return {
        "type": "choice",
        "question": question,
        "choice": choice,
        "probabilities": answer.get("probabilities", []),
        "confidence": answer.get("confidence"),
        "tokens": result.get("tokens"),
        "cost": result.get("cost"),
        "latency_ms": latency_ms,
    }


def predicate_result(
    result: dict[str, Any], question: str, latency_ms: int
) -> dict[str, Any]:
    answer = answer_of(result, question)
    if answer.get("type") == "error":
        raise DecisionError(
            "the model refused the question: "
            f"{answer.get('reason', 'error')}: {answer.get('message', '')}"
        )
    if answer.get("type") != "predicate":
        raise DecisionError(f"expected a predicate answer, got {answer.get('type')!r}")
    probability = answer.get("probability")
    if not isinstance(probability, (int, float)) or not 0 <= probability <= 1:
        raise DecisionError(f"invalid predicate probability {probability!r}")
    return {
        "type": "predicate",
        "question": question,
        "probability": probability,
        "true": probability >= 0.5,
        "tokens": result.get("tokens"),
        "cost": result.get("cost"),
        "latency_ms": latency_ms,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--surface", type=Path, help="saved state_observe JSON or surface text")
    parser.add_argument("--evidence", type=Path, help="plain text evidence instead of a surface")
    parser.add_argument("--model", default=DEFAULT_MODEL)
    parser.add_argument("--provider", default=DEFAULT_PROVIDER)
    parser.add_argument("--question", default=None)
    parser.add_argument("--instructions", default=None)
    parser.add_argument(
        "--predicate",
        metavar="STATEMENT",
        help="ask for the probability that STATEMENT is true instead of picking",
    )
    parser.add_argument("--timeout", type=int, default=120)
    parser.add_argument("--dry-run", action="store_true", help="print the request body")
    args = parser.parse_args(argv)

    if bool(args.surface) == bool(args.evidence):
        parser.error("pass exactly one of --surface or --evidence")

    try:
        if args.surface:
            evidence = load_surface(args.surface)
            candidates = action_candidates(evidence)
            instructions = args.instructions or (
                "Pick the one action that makes progress on the stated task. "
                "Ignore navigation chrome and controls that cannot advance it."
            )
        else:
            evidence = args.evidence.read_text(encoding="utf-8")
            candidates = []
            instructions = args.instructions or ""

        if args.predicate:
            request = build_predicate_request(
                args.model,
                args.provider,
                evidence,
                args.instructions or args.predicate,
                question=args.question or "predicate",
            )
        else:
            request = build_choice_request(
                args.model,
                args.provider,
                evidence,
                instructions,
                candidates,
                question=args.question or "pick",
            )
    except DecisionError as error:
        print(str(error), file=sys.stderr)
        return 2

    if args.dry_run:
        print(json.dumps(request, indent=2))
        return 0

    started = time.time()
    try:
        result = call_server(request, timeout=args.timeout)
        latency_ms = int((time.time() - started) * 1000)
        if args.predicate:
            output = predicate_result(
                result, args.question or "predicate", latency_ms
            )
        else:
            output = choice_result(
                result,
                args.question or "pick",
                {candidate["value"] for candidate in candidates},
                latency_ms,
            )
    except DecisionError as error:
        print(str(error), file=sys.stderr)
        return 3
    output["model"] = args.model
    print(json.dumps(output, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
