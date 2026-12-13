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

An additional Chromium check used one button and a fixed observation.
For `A op1 NOT (B op2 C)`, vary both connectives over AND/OR and each
leaf independently over button existence, absent combobox and unbound
entity. All 108 stored reads preserved the observation ID. For definite
results, every Boolean completion outside the decisive indices agreed.
For unknowns, the unresolved indices matched exactly the inputs whose
individual flip could change the result in some compatible completion.
This treats occurrences independently. The new JSON member added
25–44 compact bytes in those cases.

The first local workspace run hit both click fixture failures in
[#249](https://github.com/butahlecoq/browser-state/issues/249).
Neither fixture requested a predicate. The cause is unresolved. The
serial workspace rerun passed, including 158 core tests, 92 MCP tests
and 38 Chromium scenarios.

## Frozen QA-ZH v1 (`99a711d`)

Clean manifest, verified suite and harness digests, model
`opencode-go/deepseek-v4.1-flash`. Independent `qa_release.check_cell`
replay passed all six cells with complete usage and paired step logs.

| Arm | Pass | Wall s | Recorded tokens | Steps | Calls | Eval | Adjacent reads | Errors |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| State | 3/3 | 113.848 | 84754 | 36 | 38 | 3 | 6 | 3 |
| Browse | 3/3 | 159.144 | 114666 | 43 | 40 | 17 | 6 | 0 |

Six checks returned decisive support: one false negation, four true
equalities and a true two-leaf conjunction with indices `[0,1]`.
No unresolved or unavailable basis was exercised live. State errors
were two incompatible action requests and one mixed read mode on ZH3.
This one-origin comparison cannot isolate the effect of the new field
or show whether the agent used it to make decisions.
