# P1.1 — predicate waits (#231)

Hypothesis: moving an explicit refresh/check loop into the session reduces
agent calls. Sampling can cost more locally. Compare completion before cost.

## Controlled Chromium probe

`predicate_wait_samples_a_transient_change_without_replaying_input`
clicks once. The fixture increments the document title on each click and
changes a live input after 250 ms, reverting at 2.5 s. Start timing just
before the action, excluding navigation and a subsequent negative wait.

| Mode | MCP calls | Captures | Wall ms | Click count |
|---|---:|---:|---:|---:|
| Stored equality, explicit refresh every 100 ms | 8 | 4 | 478 | 1 |
| Action with equality AND changed, 2 s budget | 1 | 5 | 547 | 1 |

Both observed the transient value. The click effect remained inconclusive;
the explicit negative wait timed out. These are local samples without a
model. Fewer calls did not mean less work or lower wall time. The wait
is opt-in. It may miss transitions entirely between captures.

Mock MCP tests cover stale pins, navigation, queue gaps, invalid budgets
and unknown targets. TLC checks progress assuming finite captures and
rejects late satisfaction, redispatch and a frozen deadline.

## Compatibility

The [P0.2 baseline](predicates-2026-12-13.md) `ba42a70` had no explicit
waits in 26 state calls. In the older, separate QA v2 `e5838a7` logs,
six of eight `state_wait` requests supplied a state pin alongside text,
URL or settle. `df48add` accepts current pins and rejects stale ones on
these legacy paths. The predicate path is identical to `5d12982`.

## Frozen QA-ZH (`5d12982`)

Clean build, unchanged QA-ZH v1 and `opencode-go/deepseek-v4.1-flash`.
All six cells passed independent `qa_release.check_cell` checks with
complete usage. Steps are completed agent steps from `qa_steps`.

| Task | Arm | Wall ms | Recorded tokens | Calls | Steps | Eval | Adjacent reads | Errors |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| ZH1 | state | 67162 | 27039 | 14 | 13 | 2 | 3 | 1 |
| ZH1 | browse | 81972 | 41802 | 14 | 14 | 4 | 2 | 0 |
| ZH2 | state | 38734 | 23935 | 6 | 7 | 0 | 2 | 0 |
| ZH2 | browse | 60602 | 35595 | 12 | 13 | 4 | 2 | 1 |
| ZH3 | state | 67020 | 33646 | 14 | 15 | 3 | 2 | 0 |
| ZH3 | browse | 78414 | 42256 | 17 | 18 | 6 | 1 | 0 |

State and browse each passed 3/3. State used 172.916 s vs 220.988 s,
84,620 vs 119,653 tokens, 34 vs 43 calls and 35 vs 45 steps. Adjacent
reads were higher (7 vs 5). State also took longer than P0.2 (105.535 s).
Five actions supplied `expect`, but none supplied `wait_ms` and there
were no `state_wait` calls. This run measures compatibility, not a live
speed gain from polling. The later legacy pin change is covered by MCP
tests, not this run.
