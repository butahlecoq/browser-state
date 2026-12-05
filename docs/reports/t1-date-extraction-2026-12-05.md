# T1: cross-site date extraction works, destination resolution does not

Issue: [#91 S6.61](https://github.com/butahlecoq/browser-state/issues/91)

B1 and B3 use Booking's combined `check-in — check-out` control. T1 (trip.com)
renders two separate date textboxes, so the gate reported dates missing even
when both were set. This run generalizes the reader and tests T1.

## Change

- The active form is the region of the visible destination field. Hidden
  controls are skipped, so trip.com's hidden assistant textbox no longer owns
  the form.
- Dates come from one combined control or two separate date values in document
  order. `Mon, Dec 7` and `Thu, Dec 10` are read from the two textboxes without
  any site name.
- Guests fall back to the submitted URL (`adult=2`) when the guest button's text
  is not delivered in the control preview.
- `/hotels/` is a result-surface marker for trip.com's `/hotels/list` page.
- `state_expand query="Sort by"` is available on sort tasks; it is not used for
  T1.

## T1 result

Fresh profile, 240 s, compact 32/40:

- give-up at 169.5 s, 11 actions, 47,856 tokens;
- reached `https://us.trip.com/hotels/list?...&cityId=-1...&searchValue=**...`;
- `page.dates` = `Mon, Dec 7` / `Mon, Dec 21`;
- `page.guests` = 2;
- `page.cards` = 0.

The date and guest readers work cross-site: the URL, the visible controls, and
the page object agree on the requested 14-night stay and 2 adults.

Raw: `docs/reports/t1-date-extraction-2026-12-05/t1-final.json`.

## Why T1 still cannot answer

The destination `Ginza, Tokyo` is never resolved to a trip.com city. The
submitted URL carries `destName=Ginza, Tokyo` but `cityId=-1` and
`searchValue=**`; with no city id the results page renders no priced rows.

The destination field does not expose a suggestion list to this input path:

- filling either visible destination textbox and waiting 1, 2, 4, and 7 s
  produced no `option`/`Ginza`/`Tokyo` entity or action;
- typing as key events (instead of one `insertText`) and clicking the field
  before typing also produced no suggestions; that experiment was reverted
  because it had no observable benefit;
- `state_entities query="Ginza"` found only the input itself.

The model correctly gave up instead of inventing hotels. This is a site-level
destination-resolution blocker, not a context-policy failure.

## Regression check

- B1 after the change: success, 119.9 s, 9 actions, 33,416 tokens, visible
  `Mon, Dec 7 — Mon, Dec 21`, 10 priced rows.
- B3 with the corrected sort gate: 0/3 (see
  `docs/reports/b3-compact-2026-12-05.md`); its earlier 3/3 was a sort false
  positive and is not a regression from this change.

Raw: `docs/reports/t1-date-extraction-2026-12-05/b1.json`.

## Conclusion

The date/gate layer is now cross-site. T1 cannot be used as a success case
until trip.com resolves the destination without its autocomplete. The next
honest cross-site step is either a different second site whose destination is a
plain text query, or a generic way to select the site's resolved place from the
delivered state.
