# Grouped control addresses (#268)

**5/5 ordinary goals passed in each arm.** State used 24 stored lookups
versus 34 in [the earlier run](full-comparison-2026-12-14.md), but eval
rose from 8 to 18 and wall time increased. No end-to-end speed claim.

Clean `90bb240`, `goals-domains-v1`, same dedicated setup and reset
policy as `6fab842`. One alternating pair per goal, all admitted, no
recovery. Harness `f80345987a6bac6b24e1ce790f527f151a44bfbcf0ac0fa97ebd9c1a57c95566`.
The columns compare historical → current state. Lookups count `find`,
`expand`, `entities` and `read`, excluding screenshots and eval.

| Goal | Find | Lookups | Calls | Eval | Seconds | Prior grouped address / action items |
|---|---:|---:|---:|---:|---:|---:|
| RAIL | 7 → 4 | 9 → 5 | 23 → 20 | 0 → 3 | 114.798 → 95.219 | 5/7 |
| FINANCE | 2 → 2 | 7 → 4 | 18 → 16 | 0 → 1 | 113.301 → 70.454 | 0/9 |
| RECIPES | 2 → 2 | 6 → 6 | 23 → 20 | 4 → 6 | 112.195 → 118.629 | 0/3 |
| MAPS | 1 → 0 | 5 → 4 | 10 → 9 | 0 → 0 | 46.985 → 50.665 | 0/4 |
| VIDEO | 3 → 2 | 7 → 5 | 18 → 24 | 4 → 8 | 97.806 → 176.875 | 2/3 |

State steps 93 → 88, calls 92 → 89, errors 1 → 2, recorded tokens
289341 → 260956, wall 485.085 → 511.842 seconds. External Browse in
the new block: 93 steps, 88 calls, 38 evals, 5 errors, 199055 tokens,
453.244 seconds. Live timing varied in both arms.

An item counts if the same state and action IDs occurred in a grouped
response ending strictly before that single/batch invocation began in
the host event log. This measures availability, not adoption. Both
stations, arrival mode, hour and minute were covered. Eight RAIL views
carried 14496 bytes of group objects in compact UTF-8 JSON. No group
appeared on MAPS or RECIPES; their changes cannot be credited to grouping.
Early managed RAIL probes did not reach the form. A preliminary version
included generic sibling buttons and filled the VIDEO budget with unrelated
actions, so only field-like actions were retained before agent trials.

[Lean](../../specs/paired/ControlGroups.lean) checks the ordered candidate
model, assuming an accurate pinned resolver. It bounds item/text cost,
preserves address provenance and excludes stale references. The lookup
saving holds for a consumer that already knows the exact target and skips
a lookup on a match. It does not prove that the model recognizes that
target, or verify the Rust implementation. Chromium separately exercises
duplicate labels, omissions, old-pin rejection and live select dispatch.
