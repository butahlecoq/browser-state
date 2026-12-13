"""Translate the two frozen public matrices to Lean literals; Lean computes the sums."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(ROOT / "benchmarks/runners"))
from qa_release import costs, count

REPORTS = [
    ("qa-cursors", "5468518bfd4ec22307f9a42c3b8973f24fb30049bde274788a385aa7b43949a6"),
    ("agent-experience", "152054007da72c300a95b87f17a46fec2e624d267d2f0f32fbf188d11739a03e"),
]


def matrix(version, data, suite):
    ids = [task["id"] for task in json.loads(suite)["tasks"]]
    if data.get("manifest", data)["suite_sha256"] != hashlib.sha256(suite).hexdigest():
        raise ValueError("suite mismatch")
    if set(ids) != {f"QA{i+1}" for i in range(12 * version)} or len(ids) != 12 * version:
        raise ValueError("unexpected task inventory")
    cells = {}
    for row in data["cells"]:
        key = row["task"], row["arm"]
        if key in cells or row["status"] not in ("pass", "fail") or row["usage_complete"] is not True:
            raise ValueError("duplicate, invalid or incomplete cell")
        cost = costs(row) if version == 1 else row["cost"]
        fields = [str(row["status"] == "pass").lower()]
        fields.extend(str(count(cost[k])) for k in (
            "wall_ms", "recorded_tokens", "calls", "tool_errors", "eval", "follow_up_reads"))
        cells[key] = "⟨" + ", ".join(fields) + "⟩"
    if cells.keys() != {(task, arm) for task in ids for arm in ("state", "browse")}:
        raise ValueError("missing or unexpected pair")
    pairs = [f"⟨{t[2:]}, {cells[t, 'state']}, {cells[t, 'browse']}⟩" for t in ids]
    return f"def v{version} : List Pair := [\n  " + ",\n  ".join(pairs) + "]\n"


def main():
    source = (HERE / "Costs.lean").read_text() + "\nopen Paired\n"
    for version, (name, digest) in enumerate(REPORTS, 1):
        raw = (ROOT / f"docs/reports/{name}-2026-12-13.json").read_bytes()
        if hashlib.sha256(raw).hexdigest() != digest:
            raise ValueError(f"{name}: frozen report changed")
        suite = (ROOT / f"benchmarks/tasks/qa-combined-v{version}.json").read_bytes()
        source += matrix(version, json.loads(raw), suite)
    source += (HERE / "Observations.lean.in").read_text()
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "Paired.lean"
        path.write_text(source)
        subprocess.run(["lean", "-DwarningAsError=true", str(path)], cwd=HERE, check=True)
    print("Lean checked 12 + 24 frozen pairs and candidate bounds")


if __name__ == "__main__":
    main()
