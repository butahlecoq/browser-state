# Scoped settling prototype

The goal is a general page-settling indicator that reduces correct-observation
latency without site rules. This throwaway JavaScript prototype compares
acquisition mechanisms. It changes no product crate or contract. It does not
establish a latency winner, Rust correctness, or application completeness.
Work remains under #93 and #94.

## Reproduce

Requires Node with built-in WebSocket support and Chromium. This run used Node
26.8.2 and `/usr/bin/chromium`. Override the binary with `CHROMIUM`.
No package installation or global configuration is needed.

```bash
node --test benchmarks/readiness/*.test.mjs

node benchmarks/readiness/runner.mjs smoke \
  --out /home/butahlecoq/.cache/opencode-tmp/opencode/readiness-new-stable \
  --method all --cases stable

node benchmarks/readiness/runner.mjs smoke \
  --out /home/butahlecoq/.cache/opencode-tmp/opencode/readiness-new-survey \
  --method survey \
  --cases stable,busy,property,hidden,animation,churn,late,route,unavailable,shadow,replacement

node benchmarks/readiness/runner.mjs smoke \
  --out /home/butahlecoq/.cache/opencode-tmp/opencode/readiness-new-snapshot \
  --method snapshot \
  --cases stable,busy,property,hidden,animation,churn,late,route,unavailable,shadow,replacement

node benchmarks/readiness/verify-smoke.mjs \
  /home/butahlecoq/.cache/opencode-tmp/opencode/readiness-new-stable \
  /home/butahlecoq/.cache/opencode-tmp/opencode/readiness-new-survey \
  /home/butahlecoq/.cache/opencode-tmp/opencode/readiness-new-snapshot
```

Output directories must not exist. Every command owns one Chromium process on
a random debugging port with an ephemeral profile. Each trial owns a fresh
incognito context. The process is warm, not cold. Smoke trials disable cache and
bypass service workers. Source admission currently uses default cache,
service-worker and viewport settings, so it does not establish scored-trial
environment equivalence. Normal exit, exceptions, SIGINT and SIGTERM clean up only
owned resources. SIGKILL cannot run cleanup. No shared port, endpoint flag, or
browser-global configuration is used.

`live-manifest.json` references all six existing public sources and their
independent `fields` and `expected` definitions without changing them.
An optional source-admission command runs two outcome-only attempts per source.
It is not a scored comparison. LF2 was admitted twice during the evaluator
regression checks described below. The other five real sources were not rerun.

```bash
node benchmarks/readiness/runner.mjs preflight \
  --out /home/butahlecoq/.cache/opencode-tmp/opencode/readiness-new-admission
```

Admission rejects missing body/fields, hidden matches, wrong source/version,
exceptions and incorrect exact values. Neither admission nor the oracle uses
DCL, load, readyState, network quiet, or the candidate signal as outcome truth.
The candidate receives no selectors, expected values, oracle results, or task
fields. The outcome extractor uses a separate CDP session after the signal.
This is implementation separation, not a process security boundary.

Source admission persists each attempted row and an incremental partial summary.
Rows distinguish `source-invalid` outcomes from `transport-invalid` connection
loss and `collector-invalid` evaluation/setup/cleanup failures. A poisoned
connection aborts the batch without attempting the next context. Any failed
admission produces exit status 1. Ordinary missing-outcome expiry stops polling
before the final 100 ms rather than sending another near-expired command.
An in-flight command can still overrun and poison the transport; this remains a
failed attempted row, not a source verdict or an automatic retry.

The oracle walks rendered descendant text, including text under boxless
`display: contents` containers. It checks connection, ancestor suppression,
computed visibility and text-range layout evidence. Hidden, opacity-zero,
template and script text cannot supply an answer. Native property extraction
still checks the control's own visibility and reads its current property value.
This is DOM text evidence, not pixel OCR, occlusion testing, CSS-generated text,
or a complete implementation of CSS text transformations.

### Captured-observation credit is blocked

The live oracle reads the page after the retained capture. Those later reads
cannot establish that the retained DOMSnapshot contains the task facts.
Arbitrary CSS selector and rendered-text evaluation against retained snapshots
is unimplemented. Therefore successful live endpoints produce
`capture-unverified`, never `correct-ready`. `captureCorrect` is explicitly null.
`immediateCorrect`, `liveAtConsumptionCorrect` and `auditCorrect` describe only
their separate live reads.

`auditComplete` reports the elapsed endpoint spacing. A false value is an
incomplete requested audit. Even a true value does not exclude a change and
reversion between endpoints. `stableHorizonVerified` is always false, and
`stabilityEvidence` identifies the two-endpoint limitation. Neither incomplete
audits nor endpoint agreement establish a stable horizon.

## Mechanisms

All timestamps used for decisions are integer host-monotonic microseconds.
Navigation `t0` is immediately before `Page.navigate`. Navigation response,
commit receipt, gate signal, capture, consumer extraction and audit are recorded
separately. Browser event timestamps are retained only as raw evidence. They
are not subtracted from host timestamps.

* `dcl` matches the main-frame DOMContentLoaded lifecycle event to the returned
  navigation loader.
* `load` matches the equivalent load event.
* `http-idle0-500ms` tracks HTTP(S) request IDs, including redirect replacement,
  failure and completion, and requires zero outstanding requests for 500 ms
  after commit. A streaming HTTP response blocks. WebSocket frames and arbitrary
  service-worker work are not included. Frames are unsupported, not omitted.
* `survey` installs a MutationObserver in a document-bound isolated context.
  Exact full material is retained and compared there. Only revision counters,
  coverage and diagnostics cross CDP on ordinary samples.
* `snapshot` performs repeated DOMSnapshot and full AX captures. Exact normalized
  DOM material is compared on the host. Native property and hidden-state surveys
  supplement fields DOMSnapshot does not carry. It installs no MutationObserver.
  Its history is sampled-only, not continuously guarded.

The common field set includes DOM structure/text, fixed semantic attributes,
native value/checked/disabled/selected/readOnly/inert state and computed
display/visibility/content-visibility/hidden state. Executable script/style text
is excluded, but its DOM mutations invalidate the guarded variant. Pure
decorative transform animation is excluded. No position/actionability claim is
made. Native properties that change and revert between samples can be missed.

`reducer.mjs` is the actual pure decision unit used by both candidates.
It can also execute a JSON-lines stream beginning with
`{"kind":"init","deadline":2000000}`. Every following normalized input emits
before state, after state and decision. The driver emits this same record shape
with sequence indices. This is JavaScript, not a Rust port.

A positive candidate requires complete evidence, no positive busy, matching
route/document/installation/material/activity, at least two fresh nonoverlapping
samples, and `last.start - first.end >= 200000`. Cadence is 50 ms and maximum
sample gap is 250 ms. Acquisition gaps, route ambiguity and capture races clear
credit. Missing required evidence is unavailable. Permanent disabled is
material, never global busy. Expiry has precedence over success.

A candidate is not delivered readiness. Final DOMSnapshot/AX capture must lie
between matching fences. The normalized DOM projection must match the runtime
projection on both sides. Snapshot-carried native values/checked/selected fields
must agree too. Missing native fields are supplemented by bracketed runtime
samples. Those supplemental fields are not an atomic part of DOMSnapshot.
Change-and-revert between native samples remains a stated limit.
The snapshot contender also takes an extra final capture for this common gate.
This is not the product's canonical Rust StateBuilder acceptance pipeline.

## Bounds and coverage

Smoke trials have a 2-second gate budget and a 1.4-second audit request, with a
3.4-second hard end for protocol work. Audit coverage is explicit and can be
incomplete near the deadline. The live manifest freezes 25 seconds plus a
5-second audit for a later runner. There is deliberately no full scored live
matrix command yet.

Each scan is capped at 50,000 nodes, 8 MB estimated UTF-16 material and 40 ms
cooperative browser time. Caps return unavailable, never equal truncated
prefixes. Single native calls cannot be cooperatively interrupted; host command
expiry poisons and closes the connection. Response waits use absolute timers
even during continuous unrelated events. Message size is capped at 32 MB, total
received connection bytes at 128 MB, events at 30,000 and event bytes at 32 MB.
These are frozen experimental caps, not tuned production defaults.

The 40 ms cap is a **fixture** default and is too small for real pages. Measured
full-scan cost on the live sources is 73 ms (1,380 nodes), 112 ms (3,556 nodes),
191 ms (3,120 nodes, open shadow root), 359 ms (15,162 nodes) and 546 ms (35,023
nodes). Any live comparison must therefore set the caps from the measured need
and record them. They are environment-overridable for that experiment:

```sh
READINESS_SCAN_MS=700 READINESS_NODES=40000 \
  node benchmarks/readiness/runner.mjs smoke --out NEW_DIR --method work-survey
```

Raising the cap changes the variant, so record the caps with the results. A
full traversal per sample cannot hold a 50 ms cadence on large pages; that is a
measured design constraint, not a tuning detail.

Sampling is now incremental. The first scan after navigation does one full
traversal to build the exact baseline and detect frames/shadow roots; later
samples drain the MutationObserver and read live form-control state, so they cost
0–6 ms instead of 73–576 ms. A budget-truncated traversal does **not** enable
incremental equality: `primed` stays false and the next scan retries the full
traversal, so a partial tree is never treated as complete. A shadow host added
after the baseline is recorded as an open-shadow gap at the next sample.

Capture uses one full traversal plus a cheap closing scan instead of two full
scans, and correspondence now means gap-free, stable key, material, activity and
collector generation across the capture, not "two full projections are
byte-identical". Two further rules matter and are covered by tests:

- the freshness bound is split into candidate-to-capture and capture-to-closing,
  each within `maxGap`, so a slow capture is allowed but a stale fence is not;
- DOMSnapshot-versus-survey comparison by node index is advisory only, because
  indices do not align on pages with open shadow roots or selects.

Capture artifacts are flushed after the trial so a multi-megabyte write never
widens the closing-fence gap.

AX collection is not used by the readiness decision and is the dominant capture
cost on large pages, so it is opt-in via `READINESS_AX=1` and recorded as
`axCollected`. A capture that cannot finish inside the gate deadline returns the
explicit `capture-budget` outcome instead of poisoning the transport with a
`command-deadline`.

Supported scope is main-document light-tree semantic evidence. Any detected
child frame or open shadow root is unavailable. Open-shadow and recursive OOPIF
collection are unimplemented. Closed roots are undetectable from this collector
and explicitly excluded. There is no full composed-tree claim. Canvas/pixels,
media, CSS-generated content, AX-only semantics, arbitrary handler readiness,
atomic DOM/AX acquisition and future work
are excluded.

The persistent CDP socket records lifecycle, network, frame and context events.
It does not equate an empty queue with silence. It does not implement full
DOM-tracking invalidation outside the survey observer. Host-scheduling and
browser-native-call assumptions remain limits.

## Evidence and observer effects

`raw/` contains full wire records, Chromium stderr, normalized transitions,
capture attempts, consumer/audit outcomes and acquisition cost brackets.
`curated/summary.json` omits document bodies and transport identities.
Review raw URLs, headers and content before publishing. Failed runs are never
overwritten or retried in place.

Only survey trials install the observer. All methods pay the same final
DOMSnapshot/AX/native capture profile. Snapshot trials pay that profile on
every sample. Computed styles and checkVisibility force browser work. AX
collection can enable browser accessibility machinery. The oracle also reads
rendered text and computed visibility, but only after the gate and at audit.
There is no pre-gate oracle polling and therefore no measured `t*` availability
interval. Method signal latency and correct consumer latency remain distinct.

`check-trace.mjs` replays emitted transitions through the same actual reducer.
It detects tampering, missing records and malformed traces, but is not an
independent model or proof. Lean checking, real-source mutation controls, Rust
correspondence, release-matched product capture, driver/browser CPU and RSS
profiling, clock calibration, screenshots, full live blocks, safe interaction
tasks and statistical comparison are unimplemented. No debug-Rust versus
tuned-JavaScript algorithm comparison is made.

Local fixtures establish regressions only. The late-timer case must remain
`false-ready` with later correct content. That is a real usefulness failure
of finite quiet evidence, not a speed win. The verifier explicitly rejects
crediting it as correct-ready. No arbitrary longer sleep fixes that limit.

## Decisions

Model the Domain shaped the implementation into an evidence reducer with
separate candidate and fenced-settled outcomes.
Fix Root Causes changed the DOMSnapshot decoder for its actual `-1` empty-string
encoding after a retained failed run, instead of weakening capture equality.
Benchmark Checklist limits this gate to functional smoke evidence. It does
not select an acquisition winner from single synthetic trials.

## Evaluator regression evidence

The red-test commits precede the evaluator fix. No reducer, collector, policy,
task definitions or product crates changed.

* The real-browser boxless regression originally returned
  `{"visible":null,"boxed":null,"native":"native-value","selected":null}`.
  It now returns `{"visible":"Retry-After","boxed":"Boxed","native":"native-value","selected":"Selected"}`.
  Hidden, visibility-hidden, opacity-zero, content-hidden, template, script,
  disconnected and hidden-native bait all return null. All six unchanged task
  field definitions produce their unchanged expected values on local browser
  specimens. Those specimens are not six live-source admissions.
* The captured-pending/live-correct regression originally returned
  `{"classification":"correct-ready","capturedAnswer":"pending","liveCorrect":true,"auditComplete":true}`.
  It now returns `capture-unverified` with the same pending artifact and true
  live outcome. Both complete and incomplete endpoint spacing remain unverified.
* Injected real-CLI source failures return exit 1 with two retained
  `source-invalid` rows. Injected connection loss returns exit 1 with one
  `transport-invalid` row, a partial summary and no next attempt.
* Actual MDN LF2 source-only admission returned
  `{"task":"LF2","admitted":true,"classification":"admitted","attempt":0}`
  and the identical successful row for attempt 1. Both successful observations contain
  status `429`, name `Too Many Requests`, and header `Retry-After`.
* All 27 existing fixture smoke trials passed the updated verifier. Matching
  live endpoints remain capture-unverified. Both late-timer trials remain
  false-ready, both churn trials reach deadline, and frame/shadow gaps remain
  unavailable.

Retained local evidence lives under
`/home/butahlecoq/.cache/opencode-tmp/opencode/`.
The original parent admission evidence was not changed.

* `readiness-evaluator-red.log` and `readiness-evaluator-admission-red.log`
  retain the initial extraction and admission failures.
* `readiness-evaluator-capture-red.log` retains the captured-pending credit failure.
* `readiness-evaluator-tests.log` also retains an intermediate timing-sensitive
  test failure. Its assumption about audit spacing was replaced by checking
  the measured spacing; host scheduling can extend a sleep.
* `readiness-evaluator-tests-final.log` records all 21 passing regression tests.
* `readiness-evaluator-stable/`, `readiness-evaluator-survey/` and
  `readiness-evaluator-snapshot/` retain all 27 smoke artifacts.
* `readiness-evaluator-LF2/` retains both actual MDN admission attempts.
* `readiness-evaluator-cargo-test.log`, `readiness-evaluator-clippy.log` and
  `readiness-evaluator-fmt.log` retain the repository checks.

The evaluator is safer but not ready for scored capture-reliability or speed
claims. Retained-capture task validation and temporal outcome evidence remain
missing. Collector opacity, the closing-fence maximum-gap contract, recording
overhead, source/scored reset equivalence and connection-wide budget effects
remain independent follow-ups. No full matrix or performance comparison ran.

Fix Root Causes kept the visibility fix at rendered-text evidence rather than
adding an MDN rule. Test Behavior, Not Implementation required the actual trial
and CLI boundaries to reject false credit and preserve failures. Model the
Domain kept admission failure classes separate. The Benchmark Checklist limited
these runs to correctness evidence rather than a speed claim.

## Observation frontier (decision)

Readiness is not a completion flag. The measured evidence:

- lowering quiet from 200 ms to 33 ms gave a false-ready at 173 ms instead of
  345 ms, so quiet duration is not the lever;
- the same page settles correctly at 1,141 ms once observed work closes;
- with a persistent request, completion never arrives (deadline) while a correct
  stable observation exists at 355 ms.

This matches the external record: Time to Interactive was removed from
Lighthouse as unstable, and Playwright waits per element (stable = same bounding
box over two animation frames), not for a page-ready flag.

The prototype therefore exposes scope stability, work evidence
(`pending`/`none_observed`/`unknown`) and `future_work: unknown`, and lets the
caller choose. `READINESS_RETURN=stable` returns `stable-but-pending` at the
stable observation instead of blocking for completion:

```sh
READINESS_RETURN=stable node benchmarks/readiness/runner.mjs smoke ...
```

See `docs/reports/page-readiness-decision-2026-12-08.md`.
