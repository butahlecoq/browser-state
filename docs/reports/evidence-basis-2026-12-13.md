# P3.4 — sufficient evidence for one predicate (#248)

Hypothesis: show which witnesses matter without requiring the agent to
reconstruct nested three-valued logic or making another browser call.
This adds a bounded response field and retains all original leaves.

In the [21-pair trace](post-roadmap-qa-2026-12-13.md), 27 completed
state checks yielded 12 true, three false, six observation gaps and six
evaluated unknowns. Three had multiple leaves: four true conjuncts,
two unknown plus one true, and two unknown. In the mixed case only
indices 0 and 1 remain unresolved. These are historical observations,
not regraded results or evidence of lower decision cost.

## Checks

- Core: nested negation, masked unknowns, partial coverage, missing
  baseline, and all 15 leaves of a maximum-width expression.
- MCP: missing original ID and broken document continuity are distinct.
- Chromium: the same returning owner can decide a disjunction despite
  an impossible alternative. Separate reads of a predicate and its
  negation under conjunction must remain false as the value changes.
- Lean `decisive_suffices`: an arbitrary change outside the chosen
  support preserves a definite result in the expression model.
- TLC `EvidenceBasis`: two positive conjuncts must be witnessed in the
  same sample. The accumulation mutant violated `SameSample`.

The first local workspace run hit both click fixture failures in
[#249](https://github.com/butahlecoq/browser-state/issues/249).
Neither fixture requested a predicate. The cause is unresolved.
