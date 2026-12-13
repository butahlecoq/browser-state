# After P0–P2: paired QA (#240)

**Incomplete: 21 of 24 pairs.** State passed 19 and browse 18 on
the matched subset. State used 27.4% fewer recorded tokens, but took
14.258 s longer in aggregate. The three outstanding pairs prevent a
full-suite ranking.

## Protocol

Local Chromium, `opencode-go/deepseek-v4.1-flash`, full capture, browse
0.3.1 with the local origin-allowlist relay patch. Frozen QA v2, product
`84aaa09`, harness SHA-256
`437cf43b91c20d911b2ce3a8e7382a4bad5be15beca3166f0ef0f117d70e8d87`.
Compare the same tasks against [the earlier run](agent-experience-2026-12-13.json)
at `e5838a7`. This comparison spans multiple changes beyond P0–P2.

The server restarted during QA19 browse after 11 complete pairs.
Its event file was empty; overhead is unknown. Three full recovery
admissions stopped before any agent ran. W3C intermittently served a
verification page instead of the exercise. Retain all original outcomes,
including failures. A separate `--tasks` block covered the ten remaining
non-W3C pairs. Relative to the full inventory, the first arm flipped for
QA23, QA8, QA12 and QA16. Each block used its own origin reset list.
This split comparison is not a continuous release run or trusted CI.

Replay each recorded cell with `qa_release.check_cell`, check frozen
suite and binary digests, and measure completed steps from event logs
with `qa_steps.measurements`. Wall is the sum of recorded agent durations,
not elapsed campaign time. Recorded tokens exclude cache reads. Steps
are not provider requests. Keep the Chinese-language suite separate.

## First 21 pairs

| Arm | Strict pass | Wall s | Tokens | Steps | Calls | Eval | Adjacent reads | Tool errors |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Current state | 19/21 | 700.750 | 458244 | 193 | 179 | 31 | 29 | 8 |
| Current browse | 18/21 | 686.492 | 630907 | 213 | 194 | 43 | 44 | 2 |
| Earlier state | 18/21 | 615.742 | 420463 | 198 | 183 | 34 | 33 | 5 |
| Earlier browse | 18/21 | 714.889 | 638368 | 231 | 210 | 47 | 50 | 2 |

State gained QA13 and lost no passes. Browse gave `1 item left` instead
of `1` on QA13. Both arms supplied a string instead of the expected
integer on QA14 and QA23. All five failed answers had correct retained
page values. Preserve the strict scores. No invalid or unsupported
passes among these 42 cells; usage was complete.

State used fewer tokens in 18/21 but less wall time in only 8/21.
The largest state wall increases over the earlier run were QA7
(+22.425 s), QA11 (+16.687 s) and QA15 (+14.227 s).
Across 27 completed calls with `expect`, 12 checks were true, 12 unknown
and three false. Eight predicate waits returned one satisfaction, one
timeout and six inconclusive results. Four stopped at an observation gap.
Three consumed 21 s in total: QA7 partial scope (38 captures), QA11
unavailable target (27), QA9 timeout (10). These elapsed times are
inside the action/wait calls; removing waits would not necessarily save
that time, since the agent might poll instead.

Two malformed `contains`-style assertions used `text` in place of
entity/field/value and one `state_read` mixed an entity selector with
`expect`. Eight ordered batches yielded two complete, four partial and
two failed verdicts. No explicit base or acknowledgment was requested.

| Task | State | ms | Tokens | Steps | Browse | ms | Tokens | Steps |
|---|---|---:|---:|---:|---|---:|---:|---:|
| QA1 | pass | 28188 | 14969 | 8 | pass | 30195 | 29662 | 10 |
| QA17 | pass | 46447 | 41686 | 11 | pass | 31101 | 31319 | 10 |
| QA13 | pass | 36821 | 21901 | 10 | fail | 34646 | 31771 | 15 |
| QA2 | pass | 18315 | 14841 | 7 | pass | 18142 | 27964 | 7 |
| QA15 | pass | 33723 | 18904 | 9 | pass | 28856 | 27972 | 7 |
| QA3 | pass | 21302 | 14882 | 5 | pass | 40631 | 29660 | 10 |
| QA18 | pass | 42369 | 34619 | 13 | pass | 35352 | 31828 | 11 |
| QA22 | pass | 47873 | 33348 | 13 | pass | 43345 | 32382 | 13 |
| QA4 | pass | 21406 | 13238 | 7 | pass | 31361 | 28927 | 9 |
| QA11 | pass | 33034 | 16136 | 7 | pass | 26565 | 29838 | 11 |
| QA5 | pass | 39221 | 19688 | 10 | pass | 42232 | 29761 | 12 |
| QA10 | pass | 18088 | 15028 | 5 | pass | 23472 | 28978 | 7 |
| QA6 | pass | 26672 | 17251 | 8 | pass | 35566 | 29226 | 10 |
| QA14 | fail | 33495 | 20105 | 13 | fail | 51555 | 32098 | 17 |
| QA7 | pass | 44540 | 19190 | 9 | pass | 33213 | 29584 | 7 |
| QA23 | fail | 43411 | 26804 | 11 | fail | 39224 | 31680 | 10 |
| QA8 | pass | 25116 | 17115 | 6 | pass | 24025 | 28778 | 6 |
| QA12 | pass | 43367 | 28148 | 14 | pass | 51258 | 33507 | 20 |
| QA16 | pass | 33728 | 20832 | 9 | pass | 17453 | 27984 | 6 |
| QA9 | pass | 29167 | 20609 | 6 | pass | 18942 | 28059 | 5 |
| QA24 | pass | 34467 | 28950 | 12 | pass | 29358 | 29929 | 10 |

## Unpaired W3C outcomes

The three-task W3C block stopped at QA21 admission. Separate single-task
attempts kept the same admission checks and state-first ordering. QA19
state passed independent replay (18.795 s, 17,752 recorded tokens, eight
steps, seven calls). Browse failed source validation before agent start;
that cell is infrastructure-invalid. QA20 and QA21 failed admission
before either arm ran. The QA19 state pass is retained outside the
paired totals. Do not retry it. A future recovery needs the QA19
`--recover-from` directory and the two missing pairs. Never treat
unstarted cells as product failures or combine the blocks into a release
manifest.

## Independent QA-ZH

The [final QA-ZH gate](independence-2026-12-13.md) used the byte-identical
harness. Both passed 3/3; state vs browse took 124.151 vs 164.807 s,
74,290 vs 114,608 tokens and 31 vs 41 steps. These three tasks share
one origin. Do not pool them with QA v2 or infer a general speed ranking.
