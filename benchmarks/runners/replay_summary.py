"""Summarize live recordings without crediting blocked or ungrounded playback."""
import json
import sys
from pathlib import Path


def summarize(rows):
    admitted = [r for r in rows.values() if r.get("source_after") is True
                and r.get("agent", {}).get("status") in ("pass", "fail")]
    started = [r for r in admitted if "matched" in r.get("replay", {})]
    matched = [r for r in started if r["replay_exit"] == 0
               and r["replay"]["status"] == "intents_matched"
               and r["replay"]["matched"] > 0
               and [o["seq"] for o in r["replay"].get("omitted", [])] ==
                   (r["exploratory"] if r.get("mode") == "workflow" else [])
               and r["calls"] - len(r["replay"].get("omitted", [])) ==
                   r["replay"]["matched"] == r["replay"]["total"]
               and r["replay"]["llm_calls"] == 0]
    grounded = [r for r in matched if r.get("replay_page") is True]
    original = [r for r in admitted if r["agent"]["status"] == "pass"]
    return {
        "attempts": len(rows),
        "admitted": len(admitted),
        "agent_pass": len(original),
        "original_page_match": sum(r["original_page"] for r in admitted),
        "playback_started": len(started),
        "intents_matched": len(matched),
        "replayed_page_match": len(grounded),
        "reproduced_agent_pass_page": sum(r in original for r in grounded),
        "replayed_with_unverified_effects": sum(bool(r["replay"]["unverified"]) for r in matched),
    }


if __name__ == "__main__":
    print(json.dumps(summarize(json.loads(Path(sys.argv[1]).read_text())), indent=2))
