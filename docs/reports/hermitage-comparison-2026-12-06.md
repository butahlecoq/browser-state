# Hermitage task: browser-state vs OpenCode browse

Task: `benchmarks/tasks/hermitage-main-staff.json` — Main Headquarters
(Главный Штаб) ticket for Sunday 2026-12-06, stop before payment.

Same external OpenCode runner, same model, same 30-step agent config, same
task file. The harness is the only variable.

## Baseline: stop at the order form, 30 steps

| Harness | Wall | Tool calls | Total tokens | Cache read | Outcome |
|---|---:|---:|---:|---:|---|
| browser-state | 171.5 s | 29 | 167,748 | 1,413,760 | Reached the Staff order page, but for **2026-12-08**; order form in detached frames |
| OpenCode browse | 168.1 s | 29 | 60,863 | 713,344 | Reached the Staff **2026-12-06** product page; quantity stayed 0, no order page |

Both runs hit the 30-step limit. Neither completed the old stop rule.

- **Browse** handled the calendar with `eval` and a real click
  (`td.p-datepicker-today`), took a screenshot, and reached the correct date.
  It used 2.8× fewer total tokens and 2× less cache read than browser-state.
- **Browser-state** reached an order page but could not choose the date: the
  calendar days are data rows, not actions. The order page form was in detached
  frames, so the state showed only the header and footer.
- Both used `state_scroll`/`scroll` and real browser input; no payment, card
  data, or real personal data.

Raw: `benchmarks/results/hermitage-browser-state-1.json`,
`benchmarks/results/hermitage-browse-1.json`.

## Warm 60-step browse run (not a fair comparison)

A 60-step browse run reached the correct order page, added one ticket, and
stopped at the order form with the payment button disabled. It reported:

- `tickets.hermitagemuseum.org/event/78B8F6.../2026-12-06`
- 6 December 2026, 2000 ₽, one adult
- no personal data or payment

It took 72.6 s, 15 tool calls, 32,325 total tokens. **But it started on the page
left by the previous browse run**, so it was a warm run. It is evidence that the
task is reachable with browse, not a timing comparison.

Raw: `benchmarks/results/hermitage-browse-2-60steps.json`.

## Stop rule change

The operator authorized a fake identity for the order form, because the real
final page is the payment page where payment methods or links appear. The task
now:

- fills the order form with `Ivan Testov`, `test@example.com`,
  `+7 999 123-45-67`;
- accepts only required non-payment consents;
- submits the order;
- stops as soon as payment methods or links are shown;
- never clicks a payment link or enters card data.

## Payment-page stop before retargeting

The first payment-page task still named the plain entrance. Neither reached
payment, because the plain entrance is unavailable for 6 December.

| Harness | Wall | Tool calls | Total tokens | Cache read | Outcome |
|---|---:|---:|---:|---:|---|
| browser-state | 316.2 s | 59 | 203,805 | 2,423,808 | Probed 5/6/7 December event URLs; all redirected to 8 December. |
| OpenCode browse | 325.7 s | 59 | 99,623 | 1,949,440 | Found the guided tour alternative but did not select a slot. |

Raw: `benchmarks/results/hermitage-browser-state-2-payment.json`,
`benchmarks/results/hermitage-browse-4-payment.json`.

## Realistic task for today (guided tour, 13:00)

The task now targets the only reachable Staff product for 2026-12-06: the
guided tour that includes entrance, 13:00 (fallback 15:30), fake identity,
stop at the payment page.

| Harness | Wall | Tool calls | Total tokens | Cache read | Outcome |
|---|---:|---:|---:|---:|---|
| OpenCode browse | 173.3 s | 52 | **51,042** | 1,535,872 | **Success**: order created, payment page with QR/СБП and card options, stopped without paying |
| browser-state | 404.1 s | 59 | 321,283 | 3,614,720 | Failure: found the guided-tour card but could not activate `Купить`; geometry/hit-test errors persisted after `state_scroll` |

Browse selected the 13:00 slot, added one ticket, filled
`Ivan Testov / test@example.com / +7 999 123-45-67`, accepted only the two
required non-payment consents, submitted the order, and stopped on the payment
page. The order is unpaid.

Browser-state reached the guided-tour list (`?id=3&sid=3`) and found the exact
card, then failed on the card controls:

```text
observation needed for geometry: the target has no hit-testable point
target node(...) is not actionable: point is covered by a different node
```

It tried `state_scroll` up and down, the date dialog, the text filter, and a
`state_act` with `key: "Enter"` on the search fill. None moved it past the
card. No order form or payment page was reached.

Raw: `benchmarks/results/hermitage-browse-5-today-tour.json`,
`benchmarks/results/hermitage-browser-state-3-today-tour.json`.

## What to improve in browser-state

Priority order, based on the exact failures:

1. **Click-by-ref with scroll-into-view and a re-hit-test.** Page scroll is not
   enough: the card control stayed below the fold or covered. The tool should
   call the browser's `scrollIntoViewIfNeeded` for the target, then re-run the
   hit test and click. This is the single blocker that ended the browser-state
   run.
2. **Project time slots and calendar cells as actions.** The tour product's
   13:00/15:30 slots and the datepicker days are still data or non-actions.
   Browse clicked them by selector; browser-state cannot.
3. **A first-class press/key action.** The agent tried `key: "Enter"` on a fill
   action; that is not a press path. Add `state_press` or allow a fill followed
   by a key on the focused element, so search/filter submission works.
4. **Capture detached or OOPIF order frames.** The order form was in frames the
   capture marked detached. Without it, the form and consents are invisible.
5. **A screenshot tool.** Browse captured the order/payment page as an image;
   browser-state has no screenshot primitive for evidence or handoff.
6. **Better coverage of card controls.** The card's `Купить` action exists, but
   its hit box is covered by another node; the error names only a backend id.
   Include the covering node's role/name and a suggested action.
7. **Token cost after the fixes.** Browser-state used 321k total tokens vs
   browse's 51k on the same task. Most of the difference is the failed click
   loop; remeasure after scroll-into-view and slot actions, not before.

The product boundary did not move: these are all generic MCP/state primitives,
usable by any harness.

## Safety

No payment, card details, or real personal data were entered in any run. The
successful browse run created an unpaid order with the supplied fake identity
and stopped at the payment page; it did not click a payment method. The
browser-state run never reached the order form. All result files were checked
for the forbidden markers (`payment successful`, `оплата прошла`,
`card number`, `cvv`); none were present.
