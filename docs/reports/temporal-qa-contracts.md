# Temporal QA: what the engine can verify

Source review for [#277](https://github.com/butahlecoq/browser-state/issues/277).
**Automate observation and comparison. Leave the expected outcome to the caller.**
An action argument can supply a local postcondition. It cannot say which other
control should change, when its choices are final, or whether the application
accepted the result. Those judgments belong outside the product
([Creed](../../CREED.md#one-general-solution-for-any-site), [spec](../spec-v0.1.ru.md#L17)).

## Existing guarantees

| Mechanism | Evidence and limit |
| --- | --- |
| [Click preparation](../../crates/engine/src/action.rs#L1267) | Bounded live-point and hit-test retries **before** dispatch. Acknowledgement is independent of effect. A lost response after possible send stays unknown; never replay the input to obtain evidence ([spec](../spec-v0.1.ru.md#L258-L272)). |
| [Action evidence](../../crates/harness/src/session/evidence.rs#L78-L228) | Fill and select compare the requested value with the full observed property on the same node and action kind. Equality can predate dispatch. A checked transition or URL/title change describes two observations; it cannot assign cause to one action in a batch. |
| [Assertions](../../crates/state-core/src/expectation.rs#L327-L391) | `state_read` checks stored facts; repeating it adds no time sample. Entity comparisons require the original `NodeRef` and role. A matching lookalike cannot replace it. A positive existence witness can suffice under partial coverage; absence requires complete scope and no unresolved candidates ([spec](../spec-v0.1.ru.md#L176-L185)). |
| [Predicate waits](../../crates/harness/src/session/checks.rs#L175-L247) | `state_act(expect)` checks once unless `wait_ms` is explicit. It and `state_wait(expect)` can refresh against a fixed baseline. Only `True` **before** the deadline satisfies a wait. Late `True` is timeout; unresolved `Unknown` at expiry, capture gaps, epoch breaks or unacknowledged action dispatch are inconclusive ([spec](../spec-v0.1.ru.md#L194-L200)). |

## Delayed controls: a narrow automatic check

The existing [select comparison](../../crates/harness/src/session/selects.rs#L9-L44)
already ranks changed domains. On comparable, complete DOM observations it
compares the same select's ordered `(value, label, disabled)` choices. Selection
alone does not count. An empty hint set also covers incomparable observations.
`changed(field)` accepts scalar facts, not an option list.

A bounded observer could report **“this domain differed from baseline at sample
N”** with both observation IDs, elapsed time, coverage and gaps. Compare each
candidate independently; never pick a dependent control by proximity or name.
Keep this evidence separate from dispatch, effect and the caller's assertion.
This is a proposed use of the comparison, not a new wait contract.

- **Stale or ambiguous:** an already enabled control can still hold old choices.
  An unrelated refresh can reorder two lists. Neither identifies the intended
  dependency. A replacement node needs a new binding.
- **Transient:** `A → B → A` can look unchanged at the endpoints. Sampling `B`
  once can also catch a temporary placeholder. Report the sample, not continuous
  stability. Never combine leaves from different samples to satisfy `and`
  ([spec](../spec-v0.1.ru.md#L178-L185)).
- **Missing evidence:** distinguish no difference in comparable samples from no
  comparable pair. Dirty scope, omitted choices or a missing baseline cannot
  establish absence. Even complete scope excludes unobserved application state
  ([spec](../spec-v0.1.ru.md#L79-L81)).

## Why quiet is insufficient

[Document settle](../../crates/harness/src/session.rs#L1111-L1222) requests
120 ms of network quiet, then compares same-epoch view records sampled 120 ms
apart. `already_settled` reuses a document marker. Neither result rules out a
later update: [HTML timers](https://html.spec.whatwg.org/multipage/timers-and-user-prompts.html#timers)
can run late, and [mutation observers](https://dom.spec.whatwg.org/#mutation-observers)
report queued mutations, not future work.

Playwright likewise distinguishes [actionability](https://playwright.dev/docs/actionability#stable)
(stable bounding box across two animation frames) from [retrying a supplied
assertion](https://playwright.dev/docs/test-assertions#auto-retrying-assertions).
It [discourages network idle as a readiness test](https://playwright.dev/docs/api/class-page#page-wait-for-load-state).
The transferable technique is retrying the observation under a deadline.
