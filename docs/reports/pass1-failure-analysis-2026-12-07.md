# Why both stacks miss tasks

Tracked in #93 (product) and #94 (evaluation). Evidence: the retained first-valid
attempts indexed by `benchmarks/results/pass1-2026-12-06-final/raw-artifact-index.json`.
This analysis does not replace the frozen scores or claim every failure is a
browser-tool bug.

## What “browse” promises

The [upstream README](https://github.com/anomalyco/browse#readme) describes a browser
MCP server: tabs, reading, clicking, typing, screenshots, network capture and
human handoff. Its “Bot challenges” section explicitly describes attempted
resolution followed by human handoff. It does not promise universal autonomous
task completion. A production tool is not an infallible planner, a reachable
website, or a correctness oracle.

Our measured system is DeepSeek V4.1 Flash + OpenCode + one browser MCP stack +
the live site + finite budgets + an external evaluator. Browse uses extension
0.3.1, a locally allowlist-patched relay and dedicated headless Chromium, not the
normal logged-in personal-browser workflow. We cannot generalize this snapshot
to every model, interactive setup or browse version.

## Task-level diagnosis

| Tasks | Browser-state evidence | Browse evidence | What is established |
|---|---|---|---|
| B1 | Dates entered; redirected to undated Ginza district page; subsequent results route unavailable | Also ends on undated Ginza district page | No verified stay totals. Redirect/reset is observed; anti-bot/variant causation is not proven. |
| B2 | Destination selections reach static district/other pages rather than a dated filtered search | Partial dates on Shinjuku district page, no completed filtered answer | Search/recovery incomplete under the control-only task rule. Direct query-URL construction is forbidden for both arms. |
| B3 | Wall limit before verified sorted three-night totals | Undated Kyoto city listing; applied sort and totals not verified | Listing prices are not requested-stay totals. No isolated tool defect established. |
| T1 | Verified pass | Verified pass | Generic card extraction initially caused false negatives, corrected by retained live text, not a new attempt. |
| T2 | Verified dates, Shinjuku, three totals and per-card cancellation labels | Destination recovery stalls; a later click reports Shinjuku but retained URL/filter state remains inconsistent; no final prices | Browse tool success text is not proof of the requested final state. Agent recovery, stale refs or site updates are plausible; no isolated cause proven. |
| T3 | Kyoto autocomplete returns no matching destination; submitted city is unresolved | Reaches correctly dated Kyoto list but no verified sorted-price answer | State destination failure and browse incomplete completion are observed, not proof Kyoto is generally unsupported. |
| S1–S3 | Live navigation errors/timeouts | Same unavailable live origin; S1 obtains archive data only | Availability failure, not demonstrated inability to read a reachable menu. Archive-only is not live success. |
| AB1 | Reference mismatch | Reads monthly tables and returns 10.7% | Retained KSEA values support 3/28; fixed oracle discrepancy needs review, not a demonstrated browser-reading failure. See below. |
| AB2 | Chooses Chicago O’Hare and returns 40% | Same station and answer | Station ambiguity prevents a clean capability diagnosis; see below. |
| AB3–AB4 | Verified passes | Verified passes | State AB4 consumes much more context; completion alone is not efficiency parity. |
| Hermitage | Correct product/date/13:00, then `name expected "", current None` before dispatch | Verified unpaid order boundary, no payment action | Confirmed general state material-binding bug, independently reproduced on unrelated local controls. |

Neither a tool-call error nor an agent's own explanation alone establishes root
cause. In particular “bot variant” in an agent answer is a hypothesis, not a
confirmed cause of Booking redirects.

## Reference-oracle caveats

AB1 browse's retained KSEA monthly values show no qualifying dates in the
2020/2021 first seven September days, one in 2022 (1.52 mm on September 3)
and two in 2023 (1.52 and 1.77 mm on September 3–4) at the task's ≥0.5 mm
threshold. Three of 28 days is approximately 10.7%, consistent with its answer.
September 4, 2022 has 0.25 mm and must not be counted. An earlier version of this
analysis mistakenly counted that day and claimed 14.3%; that was an analyst
error, not an agent error. The fixed reference mismatch remains unresolved;
do not equate it with a demonstrated browser or arithmetic defect.

AB2's retained condition rows show snow on 2015, 2018, 2019 and 2023 at KORD,
consistent with 40%. KMDW has no snow rows in 2018 and does have snow in
2015/2019/2023. The task says Chicago without fixing the station. This supports
an ambiguity finding, not silently replacing the fixed oracle with either answer.
Original oracles and raw scores remain unchanged; neither hidden reference values
nor station-selection hints are added to agent context.

## Fix and new measurement

The unnamed-action regression is red on the previous engine and green with
computed-name provenance preserved. Missing name evidence is no longer converted
to a known empty name; explicit-empty and legacy known-name constraints remain.
Local MCP fixtures exercise unrelated disclosure, swatch and empty-label buttons;
engine negatives check changed/removed known names and existing identity guards.
This does not fix Booking redirects, autocomplete, agent planning or token volume.

A fresh paired comparison must be a separately labeled post-fix series: same
tasks, frozen dates, model, budgets and original oracles, one first-valid attempt
per cell. Previous attempts remain intact. Success differences cannot be attributed
solely to this patch: sites and model sampling can vary between series.
