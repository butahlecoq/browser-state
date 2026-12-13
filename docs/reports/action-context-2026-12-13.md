# Repeated action names on QA-ZH

Issue #222. The three tasks share one real origin. Each arm uses
`opencode-go/deepseek-v4.1-flash` and the existing paired runner, full
capture and the locally patched browse relay. The task inventory is
`qa-zh-v1`, SHA-256 `cdb3db8d46320e56a4c8fafdb1615922ef97f0cfd37bcdd14d90930c2f8e207f`.
Keep these results separate from the release suite. Pass means the exact
answer and retained page agreed; it does not certify intermediate steps.

## What the first trace showed

On ZH3 the two version selectors had the same accessible name and region.
Before attempting the first edit, state expanded three times, requested
entities twice and used eval twice. Queries for the panel headings did
not return the corresponding controls. The first attempted edit then used
an invalid operation override. The new hint addresses orientation, not
operation parsing or verification of generated previews.

On a fresh Chromium observation the initial compact preview showed both
headings. `state_find` by shared name returned the same two names with
different headings. `state_expand` and `state_entities` each returned
seven matches for each heading. In an independent fixture with three
identically named fields, a heading query selected only the middle field;
the browser reported `|B|` after filling it. No context was guessed for
the adjacent unrelated panel.

## Baseline (`a34526f`)

All six cells passed. Recorded tokens exclude cache reads. Steps count
completed model steps, not tool calls. Tool ms is the union of tool time
intervals; gaps are between steps, not direct provider latency.

| Task | Arm | Wall ms | Tokens | Calls | Steps | Eval | Tool ms | Gap ms |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| ZH1 | state | 56849 | 27579 | 10 | 9 | 1 | 9761 | 10341 |
| ZH1 | browse | 73307 | 34331 | 13 | 14 | 3 | 38157 | 19922 |
| ZH2 | state | 64680 | 30192 | 11 | 12 | 4 | 19617 | 19348 |
| ZH2 | browse | 57463 | 36304 | 13 | 14 | 6 | 18071 | 25805 |
| ZH3 | state | 70181 | 28178 | 17 | 16 | 7 | 14933 | 25665 |
| ZH3 | browse | 40952 | 37841 | 12 | 12 | 4 | 17102 | 13924 |

## Repeat (`d76bb49`)

All six cells passed the same per-cell recheck. Both runs had clean
manifests, the same suite hash and complete usage.

| Task | Arm | Wall ms | Tokens | Calls | Steps | Eval | Tool ms | Gap ms |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| ZH1 | state | 67083 | 22790 | 13 | 14 | 1 | 10938 | 23649 |
| ZH1 | browse | 38855 | 37646 | 11 | 12 | 4 | 10276 | 16741 |
| ZH2 | state | 73552 | 28893 | 9 | 10 | 3 | 8571 | 15847 |
| ZH2 | browse | 39541 | 35410 | 11 | 12 | 6 | 9480 | 14031 |
| ZH3 | state | 45959 | 26014 | 14 | 12 | 3 | 12123 | 16547 |
| ZH3 | browse | 99234 | 47603 | 26 | 27 | 10 | 36033 | 40024 |

ZH3 state used a checklist and one stored read after navigation before
its first edit. No tool errors. The three edits still had three adjacent
follow-up reads, as in the baseline. State wall dropped by 24.222 s on
ZH3, but browse wall grew by 58.282 s on the same task. One repeat
cannot separate the effect of the hint from variability.

Across all tasks state went from 37 to 36 steps, 12 to 7 evals and 6
to 8 follow-up reads. State used 77,697 recorded tokens vs browse 120,659
and 186.594 vs 177.630 s. State lost ZH1 and ZH2 on wall time. On ZH2
the tool union was smaller for state, while within-step time outside
recorded tools was 44.576 vs 10.950 s. That residual mixes inference,
streaming and harness overhead. No general wall-time advantage established.
