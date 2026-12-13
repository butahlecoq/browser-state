# P2.1 — acknowledged page delivery (#233)

Hypothesis: a client retaining its latest materialized page can avoid
repeating identical rendered sections. Compare against [P1.2](observed-changes-2026-12-13.md)
(3/3, 67,564 recorded state tokens, five adjacent reads). No edits to
the benchmark harness to request reuse.

## Controlled evidence

The Chromium form scenario changed a select to `2`. `next` took 387
compact JSON bytes instead of 859 after reconstruction (472 bytes
saved, excluding the request and action evidence). The title changed,
and actions, entities and regions were reusable. A separate snapshot
confirmed all three sections, URL and title. That read was validation,
not part of reconstruction.

Two consecutive compact responses in the mock MCP test reconstructed
exactly against a separate full-delivery session. Expired, ambiguous,
dirty and partial contexts produced checkpoints. Lean checks the
section-copy law for arbitrary keys and values and demonstrates why
holding the wrong base breaks it. This is a byte comparison; it does
not predict provider token accounting. Retaining one materialized
set of sections costs memory even without adoption, and opted-in calls
also compute the ordinary delta eligibility check.

## Historical eligibility

In the P1.2 logs all seven completed single-action replies reported
`Partial` in `evidence.coverage`. Separately, all 70 completed
single-action replies in the older QA v2 `e5838a7` logs did too. Those
endpoints would fail the completeness guard even with acknowledgment.
This limits the expected reach of section reuse on the live suites.
Neither audit includes batches or simulates changes to agent behavior.

## Frozen QA-ZH (`d03bbb5`)

Clean manifest, unchanged QA-ZH v1, `opencode-go/deepseek-v4.1-flash`.
All six cells passed `qa_release.check_cell` with complete usage.

| Task | Arm | Wall ms | Recorded tokens | Calls | Steps | Eval | Adjacent reads | Errors |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| ZH1 | state | 63209 | 27216 | 16 | 12 | 3 | 2 | 1 |
| ZH1 | browse | 57928 | 36791 | 15 | 16 | 7 | 2 | 1 |
| ZH2 | state | 23915 | 21894 | 5 | 6 | 0 | 1 | 0 |
| ZH2 | browse | 58262 | 40630 | 15 | 16 | 5 | 2 | 0 |
| ZH3 | state | 52850 | 28461 | 9 | 10 | 2 | 2 | 1 |
| ZH3 | browse | 55415 | 37039 | 12 | 13 | 5 | 2 | 0 |

Both passed 3/3. State used 139.974 s and 77,571 recorded tokens vs
171.605 s and 114,460 for browse. Compared to P1.2, zero lost passes,
five adjacent reads again and 10,007 more state tokens. None of the 30
state calls acknowledged a base. No live savings from reuse were observed.
