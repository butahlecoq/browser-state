# Header-keyed table fields and the decision harness

Issue: [#70 S6.40](https://github.com/butahlecoq/browser-state/issues/70)

This is the follow-up to the entity-first read surface in
`docs/reports/pass3-table-reads-2026-12-03.md`. It tries a structural
`fields` fact for table rows and re-runs the bounded decision-picker harness on
B1 against the new state.

## Fields variant

The variant adds, for a `TR` entity:

- find the nearest `TABLE`;
- collect header rows before the row (all-`TH` rows or rows inside `THEAD`);
- choose the last header row whose cell count matches the row;
- if the row has a leading row header, prepend the first header cell (for
  example `Date`) so the widths match;
- emit `fields` as `Header=Cell` pairs, for example
  `Time=11:51 PM | Temperature=0 °C | Condition=Cloudy`;
- only emit `fields` when the header names are unique. This avoids the
  ambiguous `Max/Avg/Min` repetition in multi-row headers.

The unit tests for the variant passed: a matching header produced `fields`, a
mismatched width did not, and the decision fact set kept the row facts.

## Live fields smoke

The full pass@3 attempt hit the `/tmp` quota after the first AB2 attempt and the
result file was truncated. The completed attempts recorded before the stop were:

| Task | Success | Tokens | Steps | Wall |
|---|---:|---:|---:|---:|
| AB2 rep 0 | pass | 256,018 | 117 | 1,269,827 ms |
| AB3 rep 0 | pass | 62,850 | 41 | 258,018 ms |
| AB4 rep 0 | pass | 43,346 | 16 | 188,401 ms |

AB1 was stopped after about 17 minutes without an answer. Its monthly table has a
multi-row header with repeated `Max/Avg/Min`; the uniqueness guard was added
after this observation and was not re-run on AB1.

Raw evidence: `docs/reports/table-fields-attempts-2026-12-03.json`.

### Comparison with the landed entity-first surface

| Task | Entity-first (3 attempts) | Fields (first attempt) |
|---|---|---|
| AB2 | 1/3 pass, best 500 s / 174,656 tokens | pass, 1,270 s / 256,018 tokens |
| AB3 | 3/3 pass, 51 s / 38,539 tokens | pass, 258 s / 62,850 tokens |
| AB4 | 2/3 pass, 708 s / 195,205 tokens | pass, 188 s / 43,346 tokens |
| AB1 | 0/3 | no answer after ~17 min |

The fields variant is **mixed**: AB4 is much cheaper, AB2 and AB3 are slower,
and AB1 remains unsolved. It does not show a pass@3 win over the landed
entity-first surface, and the AB2 latency is a regression. The variant is
therefore **not landed**; the code was reverted to the committed
`state_entities`/`cells` surface.

## Decision-picker B1 on the new state

The bounded decision harness (`scripts/structured_probe.py`) was run with the
landed state (not the reverted fields variant) against Booking B1:

| Metric | Previous decision B1 | New state |
|---|---:|---:|
| Success | yes | **yes** |
| Actions | 7 | **7** |
| Wall | 97 s | **97.5 s** |
| Tokens | 67,766 | 108,164 |
| Reached | district Ginza page | district Ginza page |

The action path and wall time are stable. Tokens are higher in this run, but the
task is Booking, not a table task, so the new `state_entities`/`cells` surface is
not on its path; this is treated as model/run variance, not a state regression.
The decision harness still resolves the same district result page and answers.

Raw evidence: `docs/reports/decision-b1-fields-2026-12-03.json`.

## Conclusion

- The header-keyed `fields` idea is structurally sound and tested, but the live
  smoke is mixed and too slow on AB2; it is not landed.
- The landed entity-first surface (`state_entities` + `key`/`cells`) keeps its
  pass@3 3/4 result from `docs/reports/pass3-table-reads-2026-12-03.md`.
- The decision-picker harness still solves B1 in 7 actions and ~97 s with the
  new state. It is a viable bounded harness, not a regression.

## Caveats

- One fields attempt per task; not pass@3. The run stopped on a disk quota.
- The state browser reused a persistent profile; the decision harness used a
  fresh temp profile with the consent seed.
- The B1 token difference is not attributed to the state change; Booking uses
  cards, not table rows.
