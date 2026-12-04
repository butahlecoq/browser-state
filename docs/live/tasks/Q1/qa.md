# Q1: guided QA scenario

This is a diagnostic, not a benchmark claim. The task text contains the ideal
path so we can separate "the state/action surface cannot support the step" from
"the agent did not choose the step".

Run:

```bash
python3 scripts/structured_probe.py --task Q1 --max-seconds 600
```

## Goal

Hotel in Ginza, Tokyo, 14 nights starting 2026-12-07, 2 adults. Report three
hotels with total prices.

## Ideal steps and expected observations

| Step | Action | Expected observation |
|---:|---|---|
| 1 | Click the destination field | The field is focused and accepts text |
| 2 | Type `Ginza, Tokyo` | A suggestion list appears |
| 3 | Choose the plain `Ginza, Tokyo` suggestion | The destination field holds the place, not a hotel/AI suggestion |
| 4 | Click the dates control once | A calendar opens; day cells are visible |
| 5 | Choose `December 7, 2026` | Check-in is set |
| 6 | Choose `December 21, 2026` | Check-out is set |
| 7 | Click Search in the same region as the form | Navigation starts |
| 8 | Read the district results page | Both dates are set and at least three priced cards are visible |
| 9 | Answer with three names and total prices | The answer is grounded in the result page |

If a step is unavailable or produces no visible change, report the first
mismatch instead of inventing a later step.

## What it measures

- Whether the state/action surface exposes the controls the ideal path needs.
- Whether a displayed action changes the expected state.
- Whether the agent follows a known path when the path is explicit.

It does not measure general task-solving ability and is not pooled with the
unguided B1/AB results.
