# Tab isolation

An agent can work in a second tab without replaying its actions on the first.

## Sub-features

- `tabs-open`: list and open a distinct page.
- `tabs-switch`: return and reject the other page's action.
- `tabs-close`: close the background page and reject a missing tab.
- `tabs-cursors`: invalidate continuations across open, switch and close.
- `tabs-first`: reject an old action immediately after open and after close/rebind.
- `refs-replace`: reject a browse ref after native navigation and snapshot replacement.

## How to get to it (user POV)

Navigate to `/form`. Use `state_tabs` list, open `/late`, read `Start` with
`state_snapshot`, switch back, try that click with `state_act`, then close
the second tab and try switching to tab 999999.
For the first-action cases, save the button on `/a`, open `/b` in another
tab or navigate there with `state_navigate`, then try the saved action or ref.

## Driving it with scenarios

Preconditions: fresh browser per journey. `/a` and `/b` each have one button.

- **Run the sequence:** `.agents/skills/verify-browser-state/verify drive tabs_open_switch_and_close_keep_refs_scoped`.
  Check distinct tab IDs, the stale action error after switching, the returned
  list containing only the original current tab, and the missing-tab error.
- **Immediate action:** `.agents/skills/verify-browser-state/verify drive opening_a_tab_rejects_the_previous_first_action_immediately`.
  The old click leaves `b` unchanged, a fresh click yields `clicked-b`, and
  the old click still fails after closing the active tab and returning to `/a`.
- **Continue a read:** `.agents/skills/verify-browser-state/verify drive cursors_expire_across_tab_changes_even_after_new_pages_are_issued`.
  On `/form`, after opening `/login`, switching back and closing/rebinding,
  request `state_observe` with `refresh=false, cap=1` before trying saved
  cursors. `state_expand` must reject each old token with `READ_EXPIRED`
  and deliver a page for the fresh token.
- **Mixed tools:** `.agents/skills/verify-browser-state/verify drive browse_refs_never_rebind_to_a_replacement_button`.
  Old refs fail before and after `browse_snapshot`; only the latest can click `b`.

## Gotchas

Keep the stale state/action pair from the second snapshot. Re-resolving it
after switching would exercise a different control.
For `tabs-first`, an extra snapshot before the stale attempt can mask id reuse.
