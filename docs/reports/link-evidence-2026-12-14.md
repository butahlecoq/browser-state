# Same-document link evidence (#273)

Question: can an agent get a destination paragraph with the link it
already requested, without knowing the wording or opening another page?

## Reach and negative controls

Before delivery changes, inspect the six LF roots and sources (11 distinct
URLs) in Chromium. Count literal fragment links with a unique ID, then
check for a laid-out paragraph in the target, following definition or
enclosing disclosure. This permissive screen is not the product rule.
Ensembl had no such links. Wikipedia had 125 links resolving uniquely but
no suitable paragraph. In the narrower stored-read implementation,
Rust Vec yielded disclosure bodies, Python tomllib sections and definitions,
and MDN status 102 a definition (429 did not). Role-only probes also
returned definitions on Japanese and Korean Python, none on French MDN
or W3C DOM Core. Locales are not independent domains.

On shared Chromium, `4297132` flagged unrelated pages with UnsupportedFrame.
In a differential probe a plain document and Vec both lost excerpts.
With parent-target isolation, both returned excerpts; Vec still reported
duplicate AX IDs. A Chromium fixture switches from a page with a cross-site
iframe to a plain page and back: unsupported → local evidence → unsupported.
Unknown parents and cycles remain gaps. Lean proves the singleton resolution
rule given a complete match list, not completeness of Chromium's capture.

## Frozen agent blocks

Run `python3 benchmarks/runners/live_feedback.py run --independent-pairs
--suite benchmarks/tasks/live-feedback-combined-v3.json --tasks LF1 LF2 LF3
LF4 LF5 LF6 --out NEW_DIR` with `opencode-go/deepseek-v4.1-flash`.
Each block has six admitted alternating pairs, no recovery. Recount
receipts with `python3 benchmarks/runners/decision_exposure.py NEW_DIR`.
[Baseline](decision-exposure-2026-12-14.md) and two clean builds (SHA-256):

- `4297132` links: `bb6b3218e38171d91ce224a1f3ba45241f1a89a7577897f969435e88cdc04b47`
- `67d4ef2` links + isolation: `996031176935fc084c67bce6738e1f2f08f33dcd59899fcb9b09d597734e0227`

| Block | Arm | Pass | Steps | Calls | Eval | Errors | Tokens | Wall s |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| 914a4b3 | State | 6/6 | 35 | 32 | 6 | 1 | 126771 | 179.362 |
| 914a4b3 | Browse | 5/6 | 31 | 25 | 9 | 0 | 173637 | 135.642 |
| 4297132 | State | 6/6 | 40 | 42 | 5 | 0 | 138423 | 155.940 |
| 4297132 | Browse | 6/6 | 37 | 33 | 12 | 0 | 153932 | 137.730 |
| 67d4ef2 | State | 6/6 | 32 | 29 | 0 | 0 | 123042 | 129.112 |
| 67d4ef2 | Browse | 6/6 | 42 | 40 | 15 | 1 | 185405 | 173.089 |

State lookups: 15 → 26 → 18; lookup-only steps: 12 → 18 → 15.
Only LF5 received link evidence, only in the final block. Across the
other five tasks State took 24 → 33 → 27 steps and 20 → 32 → 23 calls.
There is no general reduction versus baseline outside LF5.

| LF5 State | Steps | Calls | Eval | Tokens | Wall s |
|---|---:|---:|---:|---:|---:|
| 914a4b3 | 11 | 12 | 6 | 24178 | 62.056 |
| 4297132 | 7 | 10 | 0 | 26381 | 32.730 |
| 67d4ef2 | 5 | 6 | 0 | 18817 | 29.081 |

In the middle block three literal description searches in one assistant
message returned `rendered_text` despite zero entity matches. Thus zero
evals did not require the new relation. In the last block three parallel
finds by method name returned seven action-bound paragraphs (1324 bytes
of compact UTF-8 JSON), including all three requested descriptions.
The next answer passed exact and retained-page checks without further
reads. This demonstrates delivery and a shorter observed path, not model
attention or causation. One trajectory per cell, a coverage change,
concurrent local checks and varying Browse times preclude a speed claim.
