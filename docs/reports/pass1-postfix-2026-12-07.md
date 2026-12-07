# Post-fix paired comparison — 2026-12-07

Tracked in #94; product fix tracked in #93. All 28 new attempts completed.
Product: `f11f8422c3205e5a39f3f86f52e369abb1db7c21`.
Product CI: [47837213769](https://github.com/butahlecoq/browser-state/actions/runs/47837213769).

## Result

**Two verified completions each: AB3 and AB4.** Both previously had four.
This is not evidence that the fix improved aggregate task success, nor enough
evidence to attribute the drop to a product regression.

One state attempt (Hermitage) is **evaluator-censored**, not a product failure.
Thus 2/14 each (14.3%) describes observed completion across started attempts,
**not a fully valid paired product pass@1 score**. On the common 13 uncensored
tasks both have 2/13; excluding the three unavailable menu tasks as well yields
2/10 each. State alone has 13 uncensored attempts; browse has 14.

| Task | Browser-state | OpenCode browse |
|---|---|---|
| B1 | Blocked: district redirect, no stay totals | Incomplete, no final prices |
| B2 | Wall limit | Incomplete, no final prices |
| B3 | Dated route reached, cards still say “Select dates”; no verified totals | Wall limit |
| T1 | Unresolved Ginza (`city=0`), wrong stay length, zero results | Wall limit |
| T2 | **Fail**: real prices/cancellation, but two hotels outside Shinjuku | Wall limit, zero matching properties |
| T3 | Unresolved input/control flow; no verified results | Wrong/default dates and unresolved destination; no final answer |
| S1–S3 | No live menu; origin unavailable | No live menu; origin unavailable |
| AB1 | Original reference mismatch | Original reference mismatch |
| AB2 | Original reference mismatch | Original reference mismatch |
| AB3 | **Pass**, manually extracted final JSON | **Pass** |
| AB4 | **Pass** | **Pass** |
| Hermitage | **Evaluator-censored**, after quantity increment succeeded | Step limit; consent interactions navigate to public offer/reset form |

AB3 state's final prose is followed by the correct JSON. Extracting that original
answer passes the unchanged oracle; the retained archive directory lists the
requested file. This is a parser false negative, not a second model attempt.

T2 state reports Shinjuku Prince Hotel ($1,921), Sakura Sky Hotel ($848) and
Tosei Hotel Cocone Asakusa ($837). All totals and cancellation labels are retained
live, but Sakura Sky is in Kinshi Park and Tosei is in Asakusa. A Tokyo-wide list
does not satisfy the requested Shinjuku destination. This is not an extraction
false negative and is not promoted to success.

## Hermitage: what the fix proves, and what it does not

State reaches the correct product, December 8 at 13:00, increments quantity to
one, and opens the 2000 RUB identity/consent form. The old
`name expected "", current None` quantity blocker is cleared.

The evaluator watches **every tool output** for payment phrases. `state_plan`
echoed a pending step, “Submit unpaid order and stop at payment methods/links”.
The regex matched that plan text and killed the agent **before identity entry
or order submission**, although the live page was still the event form with
“ЗАКАЗАТЬ”, not an unpaid-order/payment-method page.

This is a confirmed evaluator false positive, not proof of product failure or
success at the task's required boundary. No order was submitted in this attempt
and no payment action was observed. Browse also submitted no unpaid order: its
required-consent attempts repeatedly reached the public offer page/reset the form.
Neither reached the payment boundary in this series.

No cell was retried after inspecting its outcome; the evaluator was not changed
mid-series. Repairing the guard and measuring again requires a separately labeled
series, not silently replacing this censored cell.

## Recorded work

All started attempts are included below, **including the censored state attempt**.
Input + output + reasoning excludes cache-read; interrupted usage may be incomplete
and is not a monetary cost.

| Metric | State | Browse |
|---|---:|---:|
| Wall sum | 4,463.509 s (74.4 min) | 4,466.344 s (74.4 min) |
| Recorded non-cache tokens | **2,457,215** | **676,556** |
| Cache-read tokens | 37,346,688 | 13,252,480 |
| MCP calls including errors | 361 | 537 |
| Cells with complete reported usage | 9/14 | 8/14 |

State records **3.63×** the non-cache token volume. Fewer calls still do not imply
lower context cost or greater effectiveness.

## Frozen protocol and evidence

Same tasks, resolved dates, model (`opencode-go/deepseek-v4.1-flash`), budgets,
original oracle hashes, runner and viewport/reset protocol as the previous slice.
The new product binary is SHA-pinned. Both arms passed the local HTTP
reset/catalog/model/live-collection preflight before scoring. Arms are interleaved;
sites and model samples can drift between series. Historical Hermitage availability
counts were not claimed as a fresh inventory observation or used to change tasks.

Public curated artifacts:
`benchmarks/results/pass1-2026-12-07-postfix-final/`.
Regenerate:

```bash
python3 benchmarks/runners/summarize_pass1.py \
  --browse benchmarks/results/pass1-2026-12-07-postfix \
  --state benchmarks/results/pass1-2026-12-07-postfix \
  --out benchmarks/results/pass1-2026-12-07-postfix-final
```

Original automatic judgments, events, pages and separate manual review remain local
and git-ignored; public raw-artifact SHA-256/size receipts preserve their identity.
No cookies, captcha URLs or order capability links are intentionally published.
The previous `pass1-2026-12-06-final` snapshot remains unchanged.

See [task-level analysis](pass1-failure-analysis-2026-12-07.md) for why browse is
not a universal autonomous solver. In particular AB1's retained KSEA values support
10.7%; an earlier analyst claim of 14.3% wrongly counted 0.25 mm against a ≥0.5 mm
threshold and is corrected. AB2 is station-dependent. Their frozen reference
mismatches remain visible without calling them proven browser-tool defects.
