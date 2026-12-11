# QA plan arm: first run

Date 2026-12-11. Suite `qa-combined-v1`, plan subset (7 tasks).
Run `~/.cache/opencode-tmp/opencode/qa-plan-arm2-2026-12-11/`.

## What was measured

The harness `qa_plan` binary drives a known plan through the same browser
endpoint. This arm has no model and no tokens; it measures completion and wall.

| Task | Result | Wall | Steps | Notes |
|---|---|---:|---:|---|
| QA1 login/logout | pass | 5.1 s | 5/5 | |
| QA2 wrong password | pass | 3.6 s | 4/4 | |
| QA3 dropdown | fail | 1.7 s | 1/3 | select domain empty on the resolved action |
| QA4 number input | pass | 1.9 s | 2/2 | |
| QA7 dynamic loading | fail | 3.0 s | 2/2 | expected false; 5 s load > 2 s settle |
| QA10 text box | fail | 7.8 s | 6/6 | fills/submit grounded to wrapper actions; no output |
| QA11 shop sort | fail | 2.8 s | 3/5 | `Login` not found after the two fills |

Totals: **3/7 pass**, 25.9 s, 23/27 steps, 2 stopped plans.

## What the failures mean

These are not assertion failures; they are grounding/timing gaps:

1. **Wrapper-owned actions.** A page-level container can own the select/button
   actions. The plan resolves the container, and the action name match is not
   enough to pick the actual control. QA3 sees `options: []`; QA10 fills two
   address fields with the same action id; QA11 cannot find the Login button.
2. **Async steps.** The plan's single 2 s settle is shorter than the 5 s dynamic
   load. QA7 dispatches, then reads before `Hello World!`.
3. **Select domain.** The option list lives on the select entity, but the
   resolved action belongs to a wrapper without `options`.

## Next

- Action-level candidates: resolve role/name against actions, including actions
  owned by a container, and carry the option domain on the action.
- A `wait` step (`text` + timeout) in the plan, not a longer blind settle.
- Re-run the plan arm after those fixes; do not add task-specific selectors or
  explicit action ids to the plans.
