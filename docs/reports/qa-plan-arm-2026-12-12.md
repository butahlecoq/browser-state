# QA plan arm — 7/7 on `qa-combined-v1`

Measured 2026-12-12. Suite: `benchmarks/tasks/qa-combined-v1.json`, plan arm
(`qa_plan` binary, no model). Browser: Chromium 155.0.8059.84, headless,
CDP `127.0.0.1:9223`. Raw numbers: [`qa-plan-arm-2026-12-12.json`](qa-plan-arm-2026-12-12.json).

```bash
python3 benchmarks/runners/qa_plan_bench.py --out <run>
```

## Result

| Task | Before | After | Wall, ms | Steps |
|---|---|---|---|---|
| QA1 login/logout | pass | pass | 5 520 | 5/5 |
| QA2 wrong password | pass | pass | 3 730 | 4/4 |
| QA3 dropdown | **fail** | pass | 2 070 | 3/3 |
| QA4 number field | pass | pass | 1 860 | 2/2 |
| QA7 dynamic load | **fail** | pass | 9 260 | 2/2 |
| QA10 text-box form | **fail** | pass | 13 740 | 6/6 |
| QA11 shop sort | **fail** | pass | 3 240 | 5/5 |

Totals: **7/7 pass, 27/27 steps, 39.6 s**. Before: 3/7, 23/27, 30.4 s.

## Root causes and fixes

These are general engine fixes, not site rules.

1. **Select option domain was lost when actions were aggregated.** On the
   dropdown page the select action belonged to a page-level container entity;
   validation looked for the `options` fact on that container and saw `[]`.
   `ProjectedAction` now carries its own `options`, captured from the select
   node, and `canonical_select_value` uses it before the entity fallback.
2. **`<input type=submit>` was a `textbox` with an empty name.** The plan asked
   for `role=button, name=Login`; the button was projected as a textbox and its
   `value="Login"` was not used as a name. `role_from_parts_with_type` maps
   submit/button/reset/image inputs to `button`, and `computed_name` uses the
   `value` attribute. The same mapping is used by projection, dispatch
   validation, and the CDP material probe, so they cannot disagree.
3. **Labels without `for` did not name form controls.** DemoQA uses
   `<div><label>Email</label></div><div><input id="userEmail"></div>`; the label
   is in the previous column. `computed_name` now checks the previous element
   sibling (and its subtree, and the parent's previous sibling column) for a
   label without `for`. It is restricted to `input`/`textarea`/`select`, so a
   button does not inherit the label of the field before it.
4. **A delayed effect was judged too early.** The dynamic-loading panel appears
   about 5 s after the click, and the text-box form renders its output after
   submit. Plan steps now accept `wait_ms` (default 6 000) and wait for
   `expected` text before the informational check. `expected` is still not a
   hard assertion.

## Regression checks

- `cargo test --workspace` — green.
- `cargo clippy --workspace --all-targets -- -D warnings` — green.
- `cargo fmt --all --check` — green.
- `structural_holdout` caught the first version of the label fix: a button after
  a labelled input inherited that label and lost the `Search` action. The fix
  was restricted to form fields; the holdout, Flat/BP equivalence, and the
  hidden/offscreen assertions pass.
- `scenarios` (real browser) — recorded in the PR run.

## Boundaries

- This is the plan arm: 7 tasks have structured plans, the other 5 have none.
  It measures grounding, action domain, and effect timing, not model behaviour.
- The agent arm is unchanged; no live-model claim follows from this run.
- The plan arm remains `report_only` in
  `benchmarks/gates/no-regression-v1.json`; the no-regression runner is #145.
