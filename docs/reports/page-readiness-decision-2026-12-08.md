# Decision: readiness is an observation frontier, not a completion flag

Tracked in #93/#94. Date 2026-12-08. Supersedes the "find one settle signal"
framing.

## What the evidence says

External precedent:

- Time to Interactive was **removed from Lighthouse 10** as a metric precisely
  because it is "overly sensitive to outlier network requests and long tasks"
  and highly variable. TTI's definition is a five-second quiet window with no
  long tasks and no more than two in-flight GETs, which is the quiescence
  approach we started from. The web platform team replaced it with LCP, TBT and
  INP rather than trying to stabilise quiescence.
- Playwright, the reference implementation for reliable browser automation, does
  not use a page-ready flag at all. It waits per element on actionability:
  visible, **stable**, receives events, enabled, not inert, where "stable" is
  "the same bounding box for at least two consecutive animation frames". Its own
  guidance is to avoid `networkidle` for readiness.

Our measurements agree with both:

| Question | Result |
|---|---|
| Does lowering the quiet interval help correctness? | No. 200 ms quiet gave a false-ready at 345 ms; 33 ms quiet gave a false-ready at **173 ms**. Faster and still wrong. |
| What separates the correct result? | Observed outstanding work. The same page settles correctly at 1,141 ms once debt closes. |
| What does a persistent request do? | Completion never arrives (deadline at 4,314 ms), while a stable observation exists at **355 ms** with correct content. |

So the distinguishing evidence is **known outstanding work**, and its cost is a
wait. No quiet threshold substitutes for it.

## Decision

The product does not expose a page "ready" or "settled" completion flag.
It exposes two independent pieces of evidence plus an optional wait:

1. **Scope stability.** The delivered observation's material and layout were
   unchanged across a recorded interval, with explicit coverage and epoch.
   This is fast (hundreds of milliseconds) and never claims the future.
2. **Work evidence.** `pending {count}` | `none_observed` | `unknown`, bounded,
   with declared exclusions (channels, workers, unobserved frames). Absence of
   evidence is not zero work.
3. **`future_work: unknown`** always. A quiet page and a page about to change
   are indistinguishable; this is stated, not hidden.

Callers choose their cost:

- Read now: `stable_but_pending` at ~340 ms, with debt attached. Correct for
  "show me the current state", unsafe for "the data has arrived".
- Wait for completion: block until debt closes, ~1.1 s here, or until the
  deadline, which is a valid nonpositive outcome.
- Wait for a specific condition: the general form, when a caller knows what it
  needs (a field, an entity, a route). This is where the spec's existing
  `wait(predicate, deadline)` primitive belongs.

This is faster than a global gate when content is already useful, correct when
completion matters, and never silently converts a loading screen into a
finished one.

## What changes in the prototype

- `work-survey` already computes `stable-but-pending`; the runner now returns it
  immediately under `READINESS_RETURN=stable` instead of waiting for `settled`
  (measured: 341 ms vs 1,141 ms on the pending-fetch fixture; 355 ms vs a 4.3 s
  deadline on a long-poll fixture).
- Default (`settled`) stays for callers that need completion.
- Quiet and max-gap are experiment parameters (`READINESS_QUIET_US`,
  `READINESS_MAX_GAP_US`), recorded with results, not magic constants.

## What is still not solved

- Relevance. A background beacon and a needed fetch look identical without goal
  knowledge, so completion mode stays conservative and can miss deadlines. That
  is a property of the problem, not a bug to hide.
- Open shadow roots (MDN) remain unobservable by DOMSnapshot.
- Captured-artifact correctness and interactive/hydration tasks are unmeasured.
- The industrial answer for "which work matters" is application signals
  (fetch-in-view, Suspense, framework hydration markers). Those are goal- or
  app-specific and stay outside the product; they can be supplied by a harness
  as a wait condition.

## Product consequence

Stop trying to build a better TTI. Ship the frontier: fast stable observation,
explicit outstanding work, explicit unknown future, and a condition wait.
That is the small interface that stays honest across a page that is finished, a
page that is still loading, and a page that never stops.
