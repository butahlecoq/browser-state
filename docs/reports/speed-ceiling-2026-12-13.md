# P3.3 — where the time went (#246)

Replay [#240](post-roadmap-qa-2026-12-13.md) at `84aaa09`: all 21
matched pairs, including failures (19 vs 18 strict passes). Separately,
QA-ZH `d6bd154` passed 3/3 on both arms. No new model runs or regrading.
Apply `timing_live_feedback.analyze` to **every** cell with its recorded
wall, not the CLI's shared-success filter. All 48 cells have complete
tool timing. Sum milliseconds per arm after unioning intervals per cell.

| Suite / arm | Wall | Tools | Between steps | In steps outside tools | Outside event span | Steps |
|---|---:|---:|---:|---:|---:|---:|
| QA v2 subset / state | 700750 | 170949 | 278122 | 160459 | 91220 | 193 |
| QA v2 subset / browse | 686492 | 199965 | 341349 | 46426 | 98752 | 213 |
| QA-ZH / state | 124151 | 36497 | 35874 | 34013 | 17767 | 31 |
| QA-ZH / browse | 164807 | 55639 | 66088 | 24139 | 18941 | 41 |

With all other intervals fixed, free tools would leave 529.801 s
(1.32×) on QA v2 and 87.654 s (1.42×) on QA-ZH. Even the 91.220 s
outside the first-to-last events exceeds the 70.075 s QA v2 target.
That span is not necessarily fixed overhead. Neither residual nor gaps
identify provider latency. Tool intervals include transport and browser.
The benchmark sums independent agent runs; parallel wall is a different
metric. These observations cannot establish a product speedup.

## What could remove decisions?

Count adjacent steps with exactly one tool each on QA v2 state. Charge
the interval between their finish timestamps to the second step, including
its preceding gap. These are observed costs, **not** removable time.

| Transition | Count | With either tool error | Interval ms | Gap ms |
|---|---:|---:|---:|---:|
| act → act | 34 | 4 | 96001 | 49376 |
| navigate → act | 10 | 1 | 39812 | 18750 |
| eval → eval | 9 | 2 | 32266 | 15254 |
| act → eval | 8 | 1 | 28566 | 13027 |
| act → read | 9 | 1 | 28315 | 14946 |
| act → wait | 3 | 0 | 20116 | 5789 |

Screen the 34 action pairs in order: four had errors, six lacked a
prior structured action list or matching next view, ten lacked an
identical second action entry at its ID across both views, and seven
reused the first ID. Seven remained (16.611 s, no explicit predicates).
Matching serialized entries does not establish owner identity, intent,
or independence. Never auto-batch these; the agent can already request
an ordered batch. Navigation and arbitrary JS may change the document.

Of nine act → read transitions, four used only a pinned predicate, four
requested entities, one mixed the modes and failed. All four predicates
used `next.state_id`. Two were standalone exists/count checks following
actions without predicates. One referenced entities from the later
view, one followed an observation gap. Neither latter case is a safe
mechanical substitution. First product
experiment: make existing one-shot `state_act.expect` easier to choose
for an already known postcondition. Measure displaced read steps and
new errors, not just adoption. Do not infer the predicate or suppress
checks of newly discovered results. Separately instrument launch-to-first
event and last-event-to-exit before changing runner lifetime. A tenfold
gain would require changes across several buckets.
