# Search the observed page

An agent can locate the Amount control by structured criteria or free text.

## Sub-features

- `search-find`: match a fillable textbox.
- `search-entities`: enumerate matching entities.
- `search-expand`: request a bounded expansion.

## How to get to it (user POV)

Navigate to `/form`. Call `state_find` with role `textbox`, name `Amount`
and action `fill`, then `state_entities` and `state_expand` with query
`Amount` and an expansion cap of 8.

## Driving it with scenarios

Preconditions: `/form` exposes the Amount textbox.

- **Compare all three:** `.agents/skills/verify-browser-state/verify drive one_search_model_answers_find_entities_and_expand`.
  Require `matched` exactly 1 for find and at least 1 for each text query.

## Gotchas

A delivery cap limits returned detail. It does not certify page completeness.
