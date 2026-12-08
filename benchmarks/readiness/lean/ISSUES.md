# Original reducer findings

These findings concern the JavaScript prototype at `8bfbb792b8cb200d3d237d68f35d48d4c4da0fc1`. They are not Rust findings. They do not establish that the current collector produces these call sequences. The parent owns reducer and contract changes.

All examples start with `initial(20, { quiet: 2, maxGap: 3 })`. An ordinary sample is the following object, with its sequence and interval replaced as stated.

```js
{
  kind: 'sample', seq: 1, start: 1, end: 1, now: 1,
  key: 'connection:target:frame:document:A', generation: 'collector:A',
  material: 1, activity: 1, coverage: 'complete', busy: false
}
```

## 1. Call time can go backward without rejection

1. `step` with the ordinary sample returns `pending`.
2. `step` with `{ kind: 'tick', now: 10 }` returns `pending`.
3. `step` with the same sample identity, `seq: 2`, and `start/end/now: 4` returns `candidate`.

The reducer compares `now` to `lastEnd`, not to the previous call's `now`. A tick does not advance `lastEnd`. The third call earns quiet credit after time has moved backward from 10 to 4.

The strict property requires backward calls to return unavailable. A caller promise that time is always monotonic could exclude this input, but that promise is not a reducer rejection guarantee. Do not silently drop this trace.

The emitted trace is named `clock-backward`.

## 2. A deadline result is not terminal

1. `step` with `{ kind: 'tick', now: 20 }` returns `deadline`.
2. `step` with the ordinary sample at time 1 returns `pending`.

`step` never guards `previous.outcome`. The expiry call also does not retain its call time. This counterexample uses backward time and shares its cause with finding 1. At monotonic times the fixed deadline prevents this revival.

The strict property treats a delivered deadline as terminal. If the intended reducer is single-use and callers must stop after deadline, document and enforce that lifecycle at its boundary. The current function alone does not provide it. Similarly, `settled` is not an absorbing state. This verifier does not impose an absorbing settled status because a reusable monitor could legitimately revoke it.

The emitted trace is named `deadline-revival`.

## 3. Capture can bypass the sample freshness gap

1. `step` with the ordinary sample at time 1 returns `pending`.
2. `step` with the same identity, `seq: 2`, and `start/end/now: 4` returns `candidate`.
3. `step` with the following fence returns `settled`.

```js
{
  kind: 'fence', seq: 3, start: 16, end: 16, now: 16,
  key: 'connection:target:frame:document:A', generation: 'collector:A',
  material: 1, activity: 1, coverage: 'complete', busy: false,
  captureStart: 14, captureEnd: 15, matchesCapture: true
}
```

The closing-sample gap is 12, exceeding `maxGap = 3`. The ordinary sample branch would restart a window for that gap. The fence branch checks identity and interval ordering but not freshness.

The strict property requires the closing sample to remain within the freshness policy. This is a contract decision, not a claim that the collector's capture is dirty. A historical quiet interval plus a separately validated later capture may be a deliberate weaker contract. If so, it must be named as such rather than described as continuous fresh settling evidence. The checker deliberately retains the stronger requested freshness obligation.

The emitted trace is named `stale-fence`.

## Reproduction

```bash
python benchmarks/readiness/lean/run.py
python benchmarks/readiness/lean/run.py --audit
```

The first command fails with four policy-violation records across these three traces. The second acknowledges the retained findings and tests the checker itself. Both preserve logs and actual transition traces in the printed cache directory. No browser is involved.
