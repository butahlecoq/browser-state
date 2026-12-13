# Select a form option

An agent can change Choice or discover why a value is unavailable.

## Sub-features

- `choice-select`: apply an enabled value.
- `choice-reject`: reject absent and disabled values without a change.

## How to get to it (user POV)

Use `state_navigate` on `/form`, then `state_act` with the returned state
and Choice select action. Check the page title with `state_snapshot`.

## Driving it with scenarios

Preconditions: title `starting`, Option 1 and Option 2 available, value `3` disabled.

- **Choose `2`:** `.agents/skills/verify-browser-state/verify drive selecting_an_option_reaches_the_page`.
  Require acknowledged dispatch and title `choice:2`.
- **Try `nope` and `3`:** `.agents/skills/verify-browser-state/verify drive selecting_an_absent_option_reports_the_domain_without_mutating`.
  Both errors list Option 1 and Option 2, the latter includes Disabled, and
  the title remains `starting`.

## Gotchas

Use option values, not display labels. Start the rejection case on a fresh page.
