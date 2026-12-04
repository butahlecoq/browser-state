# Delegating the plan to the verifier

Issue: [#84 S6.54](https://github.com/butahlecoq/browser-state/issues/84)

## Change

`--delegate-plan` asks the verifier agent to decompose the task into evidence
subgoals before the executor starts. The plan is re-injected into every
executor prompt, and an answer is accepted only if the verifier finds every
subgoal covered by the observation.

This is a real separation:

- the executor explores and acts;
- the verifier owns the task contract and coverage;
- the harness re-injects the contract so the executor cannot forget it.

## B1 plan

The verifier produced:

1. Establish the absolute check-in date for “next Monday” and the 14-night
   checkout date.
2. Confirm Ginza, Tokyo; 2 adults; 14 consecutive nights; total price, not
   per-night.
3. Identify at least three distinct Ginza hotels available for the dates.
4. Extract the total 14-night price for each hotel from the same source.
5. Verify exactly three names, each in Ginza, each with a matching total price.

## B1 run at 600 s

- 21 actions, 609.8 s, 192,080 tokens;
- reached the district page;
- at turn 12 the executor proposed:

```json
{"properties":[
  {"name":"MUJI HOTEL GINZA","total_price":"€417.64"},
  {"name":"THE BLOSSOM HIBIYA","total_price":"€358.35"},
  {"name":"Imperial Hotel Tokyo","total_price":"€494.98"}
]}
```

- the final controls showed `Select dates Mon, Dec 7 — Check-out date` — the
  check-in was set, the checkout was empty;
- the verifier did not accept the answer; the executor continued and timed out.

The attempt's JSON predates recording the verdict inline, but the final control
state and the absence of an accepted answer show the rejection path.

Raw: `docs/reports/decision-b1-planverify-600-2026-12-04.json`.

## What this tells us

- Delegating the plan worked: the subgoals are concrete, task-shaped, and
  site-agnostic.
- Delegating acceptance worked: the verifier refused an unsupported answer
  because the checkout date was missing.
- The blocker moved to **action execution**: the checkout date did not set on
  the district page. Planning and verification are no longer the limiting layer.
- This is the first precise failure boundary: not “the agent did not know what
  to do”, but “the action did not produce the expected state”.

## Next

- Inspect why the second date selection fails: calendar re-render, covered
  control, or a lost post-click state.
- Fix that at the action/observation layer generically: show the calendar state
  after each click and require a visible selected date before proceeding.
- Re-run B1 plan+verify; success means the executor can satisfy the verifier's
  contract, not merely reach the page.
