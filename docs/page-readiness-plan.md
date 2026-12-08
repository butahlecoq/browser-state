# Page readiness investigation and implementation plan

Tracked in #93, with evaluation evidence in #94.
This is the current highest-priority product work.

## Goal and scope

Give an external browser agent a fast, general indication that the page has
settled enough for an observation, with explicit reasons when it has not.
Do not require site-specific sleeps, selectors or task knowledge in the product.

The deliverable includes the algorithm, its observable contract, executable
negative cases, live-site measurements and a stated limit on what it proves.
The existing WebSocket panic stays tracked but is secondary unless it blocks
these experiments.

No finite observer can establish that arbitrary JavaScript will never change a
page again. Readiness must describe observed evidence in a declared scope and
document epoch. It must not be renamed application completeness.

## Definition of done

- The same command reproduces the old waiting behavior and evaluates the new
  candidate against independent page-content and interaction-state checks.
- Incorrect early success, deadline exhaustion and unsupported/unobserved frame
  coverage remain distinguishable.
- Epoch changes invalidate evidence. Stored reads never start observation.
- Negative cases include late DOM, hydration, requests that outlive useful
  content, animation, background churn and frame/document transitions.
- Real-site results include correctness as well as latency. Faster incorrect
  snapshots do not count as wins.
- Baselines share navigation time zero and comparable reset/cache policies.
  At least five alternating runs per measured variant report median and range.
- A Lean check covers named reducer invariants with source correspondence and
  a demonstrated broken variant. It does not claim to verify browser execution,
  all Rust code, or a latency bound that was only measured.

## Work sequence

1. Establish current waiting, capture and epoch ownership from source.
2. Build the runtime measurement command before changing the product.
3. Capture document-content-loaded, load and network-quiet baselines. Define
   exact network-quiet thresholds instead of treating implementations as equal.
4. Sketch at least two structurally different candidates. Compare scope,
   information cost, failure cases and the smallest useful interface.
5. Implement the selected candidate as an explicitly testable reducer plus
   adapter signal collection. Record the contract decision before integration.
6. Verify reducer properties with Lean where meaningful, and use runtime
   negatives for browser behavior the proof cannot cover.
7. Interleave repeated real-site measurements, count false-ready cases and
   evaluate the latency/correctness tradeoff. Retain losing candidates' results.
8. Integrate only evidence-supported behavior, update specification and
   architecture deliberately, run repository checks and publish evidence.

## Experiment discipline

Main claims use actual public sites. Local adversarial pages are product
regressions, not substitute live-site scores. Outcome checks live outside
`crates/` and are independent of candidate readiness signals.

Do not tune parameters against agent success, introduce site branches, or
change the measurement oracle between variants. Record parameter changes as
new variants. Read-only navigations and public content only; no transactions,
login, real personal data or payment.

The initial measurement target is lower time to a correct usable observation,
not the earliest possible callback. If the spread exceeds the measured gap or
the candidate skips work the baseline performs, the result is inconclusive.
Capture/projection overhead must be reported separately where observable.

## Current checkpoint

The pstack workflow is loaded. Independent source/evaluation/Lean investigations
and two complete competing design packages have been reviewed. The experimental
base retains exact semantic material inside a document-local collector and
compares it across acquisitions. Repeated full captures remain a measured
contender. Neither is integrated into the product yet.

A separate worktree contains the in-progress runtime prototype. No readiness
performance improvement is claimed. Lean 4.36.0 exists outside PATH; a
cache-only runtime pilot accepted 16 actual Rust epoch outcomes, rejected a
removed epoch guard, and accepted restored code. This is not a readiness proof.

The existing document-only wait returned an initial synthetic observation in
269 ms while a declared busy region and disabled control remained pending
until 1,200 ms. That is a regression-design counterexample, not live performance.

The semantic-only premise has since failed a stronger regression. Both survey
and repeated-snapshot candidates signalled before an already-started fetch
returned its required data. This is observable pending work, not an
unpredictable future timer. Neither candidate is eligible for product
integration. The next design must distinguish stable observed content from
known outstanding work and must expose uncertainty for opaque background
requests rather than hide it behind a longer quiet interval.

Independent review also found evaluator defects that block scored comparison:
wrong captured facts can receive credit from a later correct live read;
boxless containers lose visible descendants; preflight timeouts can lose the
partial summary. Oracle corrections are isolated from readiness-policy changes.
Opacity coverage, the final-fence sample gap, complete audit accounting and
recording overhead also need explicit resolution.

Interactive source admission is incomplete. React's documentation page loads,
but a native search-button click has not yet produced a verified dialog in the
admission probe. GitHub's public issue page and filter input are present, but
filter-application behavior still needs verification. Neither is counted as a
working interactive task or a candidate readiness result.

### Observed-work variant and its live limit

A third variant adds a bounded outstanding-work ledger: requests, redirects,
terminals, channels, parser completion, inverse revisions and visibility-affecting
animation keyframes. Positive settling now requires closed tracked work and a
fresh semantic interval. On controlled pages this fixes the two failures that
killed the earlier designs: a fetch already in flight is no longer accepted, and
a CSS opacity reveal is held until it lands, while decorative transform
animation keeps settling fast.

A live pilot over the six real sources found the real limiter: the prototype's
cooperative scan caps (40 ms, 50k nodes) make the collector return `unavailable`
on ordinary documentation pages. That is a prototype resource bound, not a site
or product verdict, and no variant is promoted from it. The next measurement is
the honest per-page cost of a complete scan, which decides whether a
full-traversal sampler is viable at all or whether sampling must be incremental.

Existing baseline timing evidence is in
[`live-feedback-v1-timing.md`](reports/live-feedback-v1-timing.md).
Those traces motivate investigation but do not identify a readiness bottleneck.
