# Hermitage Main Headquarters ticket: what the current state can and cannot do

Issue: [#92 S6.62](https://github.com/butahlecoq/browser-state/issues/92)

Task: buy a ticket for the Main Headquarters (Главный Штаб) of the State
Hermitage for tomorrow, **Sunday 2026-12-06** (Europe/Moscow), stopping at the
order/payment page. No payment, no personal data, no completed purchase.

## What works

The state captures the real flow up to the ticket cards.

- `https://www.hermitagemuseum.org/` loads in Russian and exposes the `Билеты`
  link to `https://tickets.hermitagemuseum.org`.
- The ticket page loads and lists the two Main Headquarters products:
  - `Входной билет в Главный Штаб` — valid 5–31 December;
  - `Входной билет в Главный Штаб, действительный на один проход в течение трех
    дней` — valid 6–19 December, address `Дворцовая пл., 6/8`.
- Each card carries its title, date range, address, stock text, and a `Купить`
  button as a real action. The generic projection and Russian labels are enough
  to identify the right building.
- The date filter opens a dialog region. The calendar grid is captured as data:
  `30 1 2 3 4 5 6`, `7 8 ... 13`, and so on.

## What blocks the task

1. **The purchase button is offscreen and there is no scroll action.**
   Clicking the Main Headquarters `Купить` action fails with:

   ```text
   observation needed for geometry: the target has no hit-testable point in the
   current viewport; capture again after scrolling it into view
   ```

   The action is in the state and in `state_expand`, but `state_act` refuses to
   dispatch it. The MCP surface has click/fill/select/press actions and no
   scroll action, even though the adapter has `Input::Scroll`. A model cannot
   follow the error's advice because it has no way to scroll.

2. **Calendar days are data, not actions.**
   In the date dialog the only actionable controls are two unnamed prev/next
   buttons and `Выбрать`. The day cells are `cells`/`fields` facts with no
   action, so tomorrow (`6`) cannot be selected through `state_act`.

3. **The ticket card has no URL fact.**
   The Main Headquarters card exposes `Подробнее` and `Купить` actions but no
   `href`. The only event URL reachable from a fact was the Main Museum Complex
   card (`/event/.../2026-12-05`), not the Staff. So an operator cannot navigate
   around the missing action with a direct event URL.

4. **The decision harness is still hotel-shaped.**
   `structured_probe` asks for hotel names/prices and its gate expects a
   destination plus a date range. It has no purchase-task prompt, no
   stop-before-payment rule, and no order-page oracle. This is separate from the
   state gaps above, but it means the current model loop would not complete the
   task even if the actions were clickable.

## Safety

No payment was submitted, no personal data was entered, and no order was
created. The probe stopped at the ticket list and the date dialog.

## Evidence

- Listing: 64 actions, 36 entities; the Staff cards and `Купить` actions are
  visible in the surface.
- `state_act` on the first Staff `Купить` returns the geometry error above.
- Date dialog: region 0, three actions (prev, next, `Выбрать`), calendar rows as
  data only.
- Raw: `docs/reports/hermitage-ticket-2026-12-05.json`.

## What would make this task possible

1. A generic scroll action, or viewport-aware `state_act` that scrolls the
   target into view before hit-testing. The error already names the remedy.
2. Clickable calendar cells: project day `div`/`gridcell` handlers as click
   actions, with the full date in the name, as Booking and trip.com do.
3. Expose `viewport` facts for actions (currently `unknown`) so a model can tell
   offscreen from hidden.
4. A purchase-task evaluation shape: goal, stop-before-payment rule, a safe
   order-page oracle, and no card/personal-data fields in the allowed action
   set.

Until then the honest answer is: the current state can identify the right
Hermitage ticket and date, but it cannot select the date or open the order page.

## Follow-up: `state_scroll` added

The first parity primitive is now in the bridge (`state_scroll`). It dispatches
a wheel event, recaptures, and returns a new observation/`state_id`. Retrying
the Staff purchase button while scrolling down changes the failure from “no
hit-testable point” to, once, “point is covered by a different node”, then back
to offscreen. Page-level scrolling is not enough: the ticket card sits in a
layout where the button stays covered or outside the viewport, and there is
still no click-by-ref-with-scroll-into-view or press action.

This confirms the direction in #93: parity needs element-level scroll-into-view
and a general click path, not just a page scroll delta.
