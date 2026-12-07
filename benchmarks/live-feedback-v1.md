# Live feedback v1

Tracked in #94. Replaces the **active iteration inventory**, not historical
results. The user explicitly selected real websites only.

First paired baseline is complete: state **5/6**, browse **6/6**, with a
confirmed state WebSocket-process panic on LF5 and no success-seeking retries.
See [baseline evidence](../docs/reports/live-feedback-v1-baseline.md).

## Why these cases

| ID | Real source | Exercise | Replaces problematic feedback |
|---|---|---|---|
| LF1 | Python 3.13 docs | Navigate from library index; distinguish three similar definitions | Form flows with ambiguous/incomplete evidence |
| LF2 | MDN | Find a status article from an index; extract title and associated header | Unavailable menu origin |
| LF3 | Ensembl release 101 | Navigate species directory; distinguish primary/abinitio file links | Retains the useful part of AB3 without date inference or substring-only grading |
| LF4 | PostgreSQL 17 docs | Navigate chapter; read three associated table rows | Ambiguous historical percentage/oracle |
| LF5 | Rust 1.85.0 docs | Find a struct and methods on a large page | Subjective/dynamic biography inference |
| LF6 | Wikipedia mountains | Extract ordered primary linked names from ranked rows, not alternate names | Dynamic hotel prices/filter/availability evidence |

This is a small **reference/navigation/extraction engineering suite**. Five
sources are technical references or archives, so it is not representative of
general consumer web tasks. It does not test login, checkout, dates, native
keyboard flows, complex search filters or mutation safety. It is not a new H4–H7
confirmation series. A future capability probe must use at least two unrelated
sites and satisfy the same admission contract; no site logic belongs in `crates/`.

The inventory was chosen using source verifiability, **not agent success**.
Debian returned HTTP 200 but its fetched body was “I Challenge Thee”; it was not
admitted. The initial Wikipedia row extractor wrongly returned whole rows:
admission rejected it before any agent ran. The corrected extractor selects the
primary linked name in each ranked row.

## Admission before model spend

`runners/live_feedback.py preflight --out <new-directory>`:

1. Uses the actual dedicated Chromium, not just HTTP fetches.
2. Opens and closes only its own tabs; loads every start and target page.
3. Extracts answer fields from real DOM nodes, twice per source.
4. Requires exact version/path and agreed, manually inspected primary-source facts.
5. Against that actual capture, checks the correct answer passes, changing any
   answer field fails, and no final evidence fails.
6. Writes source excerpts and semantic hashes. Any failure exits nonzero and
   rejects the whole requested batch; no silent denominator reduction.

The 20-second DOM-readiness bound is not a guarantee of internet availability.
Admission is a current health check, not a promise the site will never change.
Versioned official references reduce churn; Wikipedia and MDN can still change.
Probes wait for `document.readyState=complete`; start pages also need a nonempty
body and a heading (`h1` or `h2`). A null body never satisfies availability.

## Scoring and evidence

The task JSON separates model-visible goal/root/schema from operator-only
expected facts, source URLs and DOM extraction rules. The runner explicitly
allowlists model inputs; isolated OpenCode agents have only their arm's browser
MCP permissions. Expected answers and selectors are not appended to the page
or supplied in the prompt.

For each cell:

- Check the source and start page before the agent; abort if unavailable.
- Clear cookies/cache/known-origin storage using the historical paired reset.
  Reuse the dedicated paired profile, not a claimed fresh context.
- Check the actual MCP catalog. Pin a copied state executable by SHA-256.
- Same model and limits for both arms: DeepSeek V4.1 Flash, 420s, 60 turns,
  1M recorded input+output+reasoning tokens, cache-read separate. Arms alternate.
- Retain the agent's final **actual open pages**. Never reopen its claimed URL
  and call that its final state.
- Independently recheck source/start health after the attempt.

**Pass:** exact answer object (all fields), exact cited source/version, matching
facts in a retained agent-owned final source page, and clean agent completion.
Fragments may identify a heading; queries and version substitutions are material.
This validates an observable outcome, not the agent's internal reasoning.
It also does not certify a particular click route: browser navigation to a known
URL is allowed. A correct answer without the real retained source page still fails.

**Fail:** source checks still hold, but the agent gives a wrong/partial answer,
times out, chooses another version, leaves no grounding page or cannot complete.
Do not “repair” such failures by selecting easier replacements.

**Invalid:** pre/post source unavailable or changed, MCP setup failure or collector
exception. Stop the batch and report missing/invalid cells; do not rank a partial
matrix as complete. No automated retry hides these cases.
Explicit `--recover-from <previous-directory>` may continue an interrupted
batch into a **new** directory: every valid pass **and fail** is retained without
model work; only invalid and unstarted cells are run. Suite, model, limits,
endpoint, shared runner helper and product binary must match. Both runner hashes,
original rows and invalid-attempt overhead are retained separately. This is
infrastructure recovery, not another chance at a failed task.

Final prose followed by one complete schema-matching JSON object is parsed.
Conflicting answer objects are rejected; the parser never selects whichever
answer happens to match the oracle. Offline negatives also check missing fields,
unknown evidence, wrong pages, version/query substitution and collector failures.
The old all-tool-output payment substring guard is not used: these tasks have
no purchase block or authorization to transact.

`summary.json` retains every row; `metrics.json` separates pass/fail/invalid and
marks whether a complete valid pairing exists. Time, tokens and calls include
all started attempts, including invalid overhead. In-flight usage may be missing;
tokens are not monetary cost.

## Iterating

1. Establish and retain a full paired baseline after successful source admission.
2. Pick a **general** observed capability/context defect, not a site selector.
3. Reproduce it with an offline regression at the product seam.
4. Run the affected task pair for a quick signal; keep every attempt.
5. Run the frozen full gate before calling it an improvement. Compare per-task
   completion, time and tokens, with repeated series for stochastic variation.
6. If the suite/oracle changes, bump its version and establish a new baseline.

Fast command without a model:

```sh
python3 -m unittest discover -s benchmarks/runners -p 'test_live_feedback.py'
```

One paired probe:

```sh
cargo build -p state-harness
python3 benchmarks/runners/live_feedback.py run --tasks LF1 \
  --out benchmarks/results/live-feedback-private-LF1-unique
```

Omit `--tasks` for six tasks × two arms. Output directories cannot already exist.
Private raw results remain git-ignored; publish only reviewed summaries/excerpts
and raw SHA/size receipts. Do not copy transcript cookies or capability URLs into
public reports. This suite is for iterative development, not a hidden holdout or
an official AssistantBench score.

Curated publication (does not run a model):

```sh
python3 benchmarks/runners/publish_live_feedback.py \
  --source benchmarks/results/live-feedback-private-v1-recovery \
  --out benchmarks/results/live-feedback-v1-baseline
```

The publisher rechecks every claimed pass against its retained evidence, marks
partial/invalid matrices incomplete, separates invalid-attempt overhead, and
copies only whitelisted answers/evidence/metrics plus original SHA/size receipts.
It never copies raw transcripts/tool outputs. Publication also requires a new
output directory.

The initial v1 baseline exposed a probe bug: the root's unknown body (`None`)
was accidentally compared to an expected `None` and accepted before loading.
An offline staged-DOM regression reproduced it; corrected probes wait past
empty and header-only states. Three actual PostgreSQL probes then returned the
complete 5,083-character chapter instead of 0/125 characters. The initial LF4
state attempt remains invalid; it is not retroactively called a pass from a
reopened page. Already-captured evidence is now persisted before later health
checks, so a failed health check cannot discard it.
