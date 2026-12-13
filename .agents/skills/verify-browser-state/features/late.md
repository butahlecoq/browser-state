# Observe delayed content

An agent can follow a click through a delayed page update or wait explicitly.

## Sub-features

- `late-refresh`: observe the changed title.
- `late-wait`: distinguish a successful wait from a timeout.
- `late-settle`: recognize an already settled scope.

## How to get to it (user POV)

Navigate to `/late` and click Start with `state_act`. Refresh with
`state_observe` and read `state_snapshot`, or use `state_wait` for text
and then `settle: true`.

## Driving it with scenarios

Preconditions: a fresh Start button for each path.

- **Refresh:** `.agents/skills/verify-browser-state/verify drive late_content_after_click_becomes_observable`.
  Require acknowledged dispatch and title `late:done` within five seconds.
- **Wait:** `.agents/skills/verify-browser-state/verify drive explicit_wait_finds_late_content_and_settles_once`.
  `Hello World!` yields `satisfied`, `never appears` yields `timeout`, and
  successive settle calls return `scope_stable` then `already_settled`.

## Gotchas

An early snapshot can precede the update. The intentional timeout is a
tool result, not a harness timeout.
