#!/usr/bin/env python3
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
SOURCE = HERE.parent / "reducer.mjs"
LEAN = Path.home() / ".elan/toolchains/leanprover--lean4---v4.36.0/bin/lean"
CACHE = Path.home() / ".cache/opencode-tmp/opencode"

MUTANTS = {
    "route": ("input[k] === w.last[k]", "(k === 'key' || input[k] === w.last[k])"),
    "generation": ("input[k] === w.last[k]", "(k === 'generation' || input[k] === w.last[k])"),
    "unavailable": ("if (!evidence(input))", "if (false)"),
    "busy": ("if (input.busy)", "if (false)"),
    "quiet": ("input.start - next.first.end >= state.policy.quiet", "true"),
    "gap": ("input.start - w.last.end <= state.policy.maxGap", "true"),
    "capture": ("input.matchesCapture !== true", "false"),
    "capture-order": ("input.captureStart < w.last.end", "false"),
    "deadline": ("input.now >= state.deadline", "false"),
    "deadline-drift": ("state.lastSeq = input.seq;", "state.deadline += 1; state.lastSeq = input.seq;"),
    "reset": ("state.lastEnd = input.now;", "state.lastEnd = -1;"),
    "loss": ("return finish('unavailable', input.reason);", "return finish('pending', input.reason);"),
    "progress": ("return finish('candidate', 'sampled-quiet',", "return finish('pending', 'sampled-quiet',"),
    "monotonic-call": ("input.now < state.lastNow", "false"),
    "call-high-water": ("state.lastNow = input.now;", "state.lastNow = state.lastEnd;"),
    "deadline-terminal": ("if (state.outcome === 'deadline') return finish('deadline', 'budget');", ""),
    "fence-freshness": (
        "input.captureStart - w.last.end > state.policy.maxGap ||\n        input.start - input.captureEnd > state.policy.maxGap",
        "false",
    ),
}


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def command(args, log, expect=None, env=None, cwd=None):
    result = subprocess.run([str(x) for x in args], text=True, capture_output=True, env=env, cwd=cwd)
    log.write_text(result.stdout + result.stderr)
    if expect is not None and (result.returncode == 0) != expect:
        raise RuntimeError(f"unexpected exit {result.returncode}: {' '.join(map(str, args))}\n{log.read_text()}")
    return result


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--audit", action="store_true", help="also verify source mutants and parser controls")
    parser.add_argument("--legacy", action="store_true", help="replay the historical 8bfbb79 findings and audit")
    args = parser.parse_args()
    root = Path(tempfile.mkdtemp(prefix="readiness-lean-", dir=CACHE))
    print(f"artifacts {root}", flush=True)
    if args.legacy:
        legacy = root / "legacy"
        (legacy / "lean").mkdir(parents=True)
        for name in ["reducer.mjs", "lean/run.py", "lean/emit.mjs", "lean/Check.lean",
                     "lean/counterexamples.json"]:
            contents = command(["git", "show", f"3366971:benchmarks/readiness/{name}"],
                               root / f"legacy-{Path(name).name}.log", True).stdout
            (legacy / name).write_text(contents)
        result = command(["python3", legacy / "lean/run.py", "--audit"],
                         root / "legacy-audit.log", True, cwd=legacy)
        print("historical schema v1 / original source only", flush=True)
        print(result.stdout.strip(), flush=True)
        return 0
    version = command([LEAN, "--version"], root / "version.log", True)
    require("version 4.36.0," in version.stdout, "expected Lean 4.36.0")
    command([LEAN, "-o", root / "Check.olean", HERE / "Check.lean"], root / "proof.log", True)
    runner = root / "Run.lean"
    runner.write_text("import Check\n")
    env = {**os.environ, "LEAN_PATH": str(root)}

    def check(path, mode, log, expect=None):
        return command([LEAN, "--run", runner, path, mode], log, expect, env)

    print("kernel proofs PASS", flush=True)
    baseline = root / "baseline.json"
    command(["node", HERE / "emit.mjs", SOURCE, baseline], root / "emit.log", True)
    trace = json.loads(baseline.read_text())
    require(trace["sourceHash"] == hashlib.sha256(SOURCE.read_bytes()).hexdigest(), "wrong source hash")
    print(f"schema v{trace['version']} source SHA-256 {trace['sourceHash']}", flush=True)
    result = check(baseline, "correspondence", root / "correspondence.log", True)
    print(result.stdout.strip(), flush=True)
    strict = check(baseline, "strict", root / "strict.log")
    print((strict.stdout + strict.stderr).strip(), flush=True)
    require(strict.returncode == 0, "current source violates strict policy")
    if not args.audit:
        return strict.returncode
    for case in trace["cases"]:
        if case["name"] in ["clock-backward", "deadline-revival", "stale-fence"]:
            (root / f"{case['name']}.json").write_text(json.dumps(case, indent=2))
    broken = {
        "empty": "",
        "truncated": baseline.read_text()[:-50],
        "no-cases": json.dumps({**trace, "cases": []}),
        "missing-case": json.dumps({**trace, "cases": trace["cases"][:-1]}),
        "malformed": '{"version": 1, "cases": false}',
        "old-schema": json.dumps({**trace, "version": 1}),
    }
    changed = json.loads(baseline.read_text())
    changed["cases"][0]["rows"][1]["before"]["lastSeq"] = 9
    broken["broken-chain"] = json.dumps(changed)
    changed = json.loads(baseline.read_text())
    changed["cases"][0]["rows"].pop()
    broken["missing-row"] = json.dumps(changed)
    changed = json.loads(baseline.read_text())
    changed["cases"][0], changed["cases"][1] = changed["cases"][1], changed["cases"][0]
    broken["reordered-case"] = json.dumps(changed)
    for name, text in broken.items():
        path = root / f"bad-{name}.json"
        path.write_text(text)
        check(path, "correspondence", root / f"bad-{name}.log", False)
    no_success = root / "no-success.json"
    command(["node", HERE / "emit.mjs", SOURCE, no_success, "without-success"],
            root / "no-success-emit.log", True)
    result = check(no_success, "correspondence", root / "no-success.log", False)
    require("vacuous trace" in result.stderr, result.stderr)
    print(f"parser/envelope negative controls PASS ({len(broken)}); nonvacuity rejection PASS", flush=True)
    original = SOURCE.read_text()
    for name, (old, new) in MUTANTS.items():
        require(original.count(old) == 1, f"ambiguous mutation site {name}")
        directory = root / name
        directory.mkdir()
        source = directory / "reducer.mjs"
        source.write_text(original.replace(old, new))
        output = directory / "trace.json"
        command(["node", HERE / "emit.mjs", source, output], directory / "emit.log", True)
        result = check(output, "correspondence", directory / "check.log", False)
        require("actual-JS correspondence failure" in result.stderr, result.stderr)
        print(f"real-source mutant {name} REJECTED", flush=True)
    restored = root / "restored.json"
    command(["node", HERE / "emit.mjs", SOURCE, restored], root / "restored-emit.log", True)
    require(restored.read_bytes() == baseline.read_bytes(), "restored trace differs from baseline")
    check(restored, "strict", root / "restored.log", True)
    print("restored actual source strict PASS; audit PASS", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
