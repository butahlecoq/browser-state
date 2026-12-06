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

Browser-state first reached the guided-tour list (`?id=3&sid=3`) and found the
exact card, then failed on the card controls:

```text
observation needed for geometry: the target has no hit-testable point
target node(...) is not actionable: point is covered by a different node
```

The root cause was general: `DOM.getNodeForLocation` takes document
coordinates, but the adapter subtracted the scroll offset first, so every hit
test on a scrolled page missed. After the coordinate fix and live
`getBoundingClientRect`, browser-state reran the same task:

- 309.3 s, 59 tool calls, 233,209 input + 4,308 output + 15,594 reasoning
  tokens;
- clicked the guided-tour card and reached
  `/event/977BD075.../2026-12-06/15:30` (13:00 redirected to 15:30);
- stopped at the quantity widget: its `+` is a `<div>` with no role, tabindex,
  or onclick, so the projection exposes no action for it;
- no order form or payment page.

Raw: `benchmarks/results/hermitage-browse-5-today-tour.json`,
`benchmarks/results/hermitage-browser-state-3-today-tour.json`,
`benchmarks/results/hermitage-browser-state-5-livehit.json`.

## What to improve in browser-state

The hit-test coordinate bug and the live click point are fixed. Priority now:

1. **Project observed interactive non-semantic elements.** The quantity `+`
   is a `<div>` with a Vue listener, no role, tabindex, or onclick. The new
   general increment preserves CDP `isClickable` evidence and projects Click
   candidates, verified on local disclosure and swatch fixtures. Cursor,
   tabindex, classes, and filenames are not proof of behavior or names.
   The external task has not been rerun for this increment; usable context
   for unnamed controls and delegated handlers remains an open gap.
2. **Explicit keyboard operation.** `state_act` now supports `operation=press`
   and `operation=type`, with native form/editor tests and redirected-focus
   protection. The earlier claim that no press path existed was too broad:
   a key-only Fill fallback already existed, but key together with value was
   silently ignored. That combination now fails explicitly. This task has not
   been rerun with the keyboard increment.
3. **Diagnose frame capture gaps.** Earlier captures reported detached frames;
   this does not establish that the order form lived in those frames or that
   OOPIF was the cause. Establish the missing content and route before fixing.
4. **A screenshot tool.** Browse captured the order/payment page as an image;
   browser-state has no screenshot primitive for evidence or handoff.
5. **Cover detail and bounded retry.** The hit test is correct now, but a
   covered point still reports only a backend id. Include the covering node's
   role/name and a dismissal hint.
6. **Token cost after the fixes.** Browser-state used 321k total tokens vs
   browse's 51k on the earlier task. Remeasure after interactive projection,
   not before.

The product boundary did not move: these are all generic MCP/state primitives,
usable by any harness.

## Safety

No payment, card details, or real personal data were entered in any run. The
successful browse run created an unpaid order with the supplied fake identity
and stopped at the payment page; it did not click a payment method. The
browser-state run never reached the order form. All result files were checked
for the forbidden markers (`payment successful`, `оплата прошла`,
`card number`, `cvv`); none were present.
