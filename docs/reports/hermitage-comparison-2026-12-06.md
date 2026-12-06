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

## Payment-page stop, fresh 60-step runs

Both runs started from a fresh agent tab and used the updated task (fake
identity, stop at the payment page). Neither reached the payment page.

| Harness | Wall | Tool calls | Total tokens | Cache read | Outcome |
|---|---:|---:|---:|---:|---|
| browser-state | 316.2 s | 59 | 203,805 | 2,423,808 | Probed 2026-12-06/05/07 event URLs; all redirected to 2026-12-08. Reported the plain Staff ticket unavailable on 6 December. |
| OpenCode browse | 325.7 s | 59 | 99,623 | 1,949,440 | Found that the plain entrance is unavailable on 6 December, then found a **guided tour** ticket for the Главный Штаб that includes entrance, with 13:00/15:30 slots on 6 December. Did not select a slot or submit. |

Both hit the 60-step limit. Browse again used about half the tokens of
browser-state (99.6k vs 203.8k) and found the only 6 December product that
includes Staff entrance; browser-state proved the plain products start on
8 December but missed the tour alternative.

Raw: `benchmarks/results/hermitage-browser-state-2-payment.json`,
`benchmarks/results/hermitage-browse-4-payment.json`.

## Availability finding

For 2026-12-06 the plain `Входной билет в Главный Штаб` products are not
available: the ticket site redirects 5/6/7 December event URLs to 8 December,
and the site text says the free Hermitage Day tickets for 6 December are
exhausted online. The only 6 December product found is the guided tour
`Экскурсионная путевка на обзорную экскурсию в Главный Штаб, включая стоимость
входного билета`, which includes entrance.

If that tour ticket counts as “a ticket to the Main Headquarters”, the task is
still open and needs a slot selection plus the order form. If only the plain
entrance counts, the task is blocked by availability, not by the harness.

## Safety

No payment, card details, or real personal data were entered in any run. The
warm browse run and the browser-state run were inspected for the forbidden
markers (`payment successful`, `оплата прошла`, `card number`, `cvv`) and
reported none.
