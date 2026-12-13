# Tab isolation

An agent can work in a second tab without replaying its actions on the first.

## Sub-features

- `tabs-open`: list and open a distinct page.
- `tabs-switch`: return and reject the other page's action.
- `tabs-close`: close the background page and reject a missing tab.

## How to get to it (user POV)

Navigate to `/form`. Use `state_tabs` list, open `/late`, read `Start` with
`state_snapshot`, switch back, try that click with `state_act`, then close
the second tab and try switching to tab 999999.

## Driving it with scenarios

Preconditions: fresh browser, one form tab after navigation.

- **Run the sequence:** `.agents/skills/verify-browser-state/verify drive tabs_open_switch_and_close_keep_refs_scoped`.
  Check distinct tab IDs, the stale action error after switching, the returned
  list containing only the original current tab, and the missing-tab error.

## Gotchas

Keep the stale state/action pair from the second snapshot. Re-resolving it
after switching would exercise a different control.
