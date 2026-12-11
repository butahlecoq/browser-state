# Plan-driven QA runner

Status: implemented as `state_run_plan`, 2026-12-11. Issue #118.

## What it is

A known QA scenario can be executed as an ordered plan instead of free-form
agent exploration. Each step names a semantic target, not a selector. The runner
resolves the target on the current state, acts through the normal validated
action path, and records the effect.

It is optional. It does not replace the agent; it removes the "what next" and
"where is it" loops when the scenario is already known.

## Plan shape

```json
{
  "plan": [
    { "navigate": "https://the-internet.herokuapp.com/login" },
    {
      "target": { "role": "textbox", "name": "Username", "action": "fill" },
      "value": "tomsmith"
    },
    {
      "target": { "role": "textbox", "name": "Password", "action": "fill" },
      "value": "SuperSecretPassword!"
    },
    {
      "target": { "role": "button", "name": "Login", "action": "click" },
      "expected": "You logged into a secure area!"
    },
    {
      "target": { "role": "link", "name": "Logout", "action": "click" },
      "expected": "You logged out of the secure area!"
    }
  ]
}
```

A step is either `navigate` or a `target` action. `expected` is informational:
the report says whether the text is present after the step, but the run does not
fail on it. `skip_if_expected` skips a step when the text is already present.

## Resolution rules

- `role`, `name`, `region`, and `action` are filters over the current stored
  state; no CSS, ids, or site-specific rules.
- A real entity of the requested role wins over a page-level container that
  only carries a matching action role; otherwise a wrapper makes every target
  ambiguous.
- The step runs only when exactly one candidate matches.
- Zero matches stops the plan with `matched no target`.
- Multiple matches stops the plan with `matched N targets; narrow it` and
  returns the candidates. It never guesses.
- The action id is chosen from the resolved entity; the normal
  prepare/validate/act path still enforces material context, action domain, and
  dispatch/effect semantics.

## Report

```json
{
  "completed": 3,
  "total": 5,
  "steps": [
    {"index": 0, "status": "completed", "url": "..."},
    {"index": 1, "status": "completed", "action_id": 1, "dispatch": "acknowledged",
     "effect": "inconclusive", "detail": "value old -> tomsmith",
     "expected_observed": null, "url": "..."}
  ],
  "stopped_reason": "step 3 matched 2 targets; narrow it",
  "candidates": [ ... ]
}
```

`completed` counts completed and skipped steps. A stopped plan still returns the
completed prefix and the candidates that caused the stop.

## Generalization boundary

- No selectors, site names, routes, or task branches in `crates/`.
- The same runner works for any page: login, form, select, multi-page.
- The plan is data; the product ships the executor and the resolution rules.
- Expected text is a hint, not an oracle. The final observable state remains the
  completion gate.

## Tests

- `plan_runner_navigates_and_fills_by_semantic_target`.
- `plan_runner_stops_on_an_ambiguous_target` (two candidates, no dispatch).
- `plan_runner_skips_a_step_whose_expected_text_is_present`.

## Live check

On the public login demo, the plan `navigate → fill Username → fill Password →
click Login → click Logout` completed **5/5**:

- `Login` and `Logout` dispatched, URL changes reported as satisfied;
- both `expected` checks observed (`You logged into a secure area!`,
  `You logged out of the secure area!`);
- targets were only `role` + `name` + action kind; no selectors.

The first attempt stopped at `Logout` because a page-level container owned all
actions. `state_find` now prefers a direct entity of the requested role and
drops action-role-only wrappers when a direct match exists; the plan runner
selects the action by target name. That is the general fix for wrapper-owned
actions, not a site rule.
