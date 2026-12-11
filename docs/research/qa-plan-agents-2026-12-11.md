# Plan-compiled QA agents: research note

Status: research, 2026-12-11. Issue #112. No product change.

## Question

In QA the scenario is known before the run: 5–15 semantic steps, each with an
expected result. Everything needed is assumed to exist on the site. Does that
change the architecture enough to beat an open-ended browsing agent?

Short answer: **yes, but the lever is not a site crawler.** It is compiling the
known plan into typed steps with pre/postconditions, resolving each target from
the current state, and verifying the effect deterministically. The crawler is at
most a targeted one-hop prefetch.

## The reframing

Open-ended browsing is a search problem: the agent does not know the route, so
it must observe, decide, and backtrack. A QA scenario is a **partially observed
control problem with a known plan**:

- the sequence of user intents is given;
- the expected postcondition of each step is given;
- the unknown is the *grounding*: which current element realizes the intent,
  and whether the effect actually happened.

So the cost moves from "what to do next" (model reasoning over the whole page)
to "where is the target and did it work" (index lookup plus a diff). That is a
much smaller observation and a much smaller model role.

Formally, a step is `(precondition, action, postcondition)` over the current
state `s` and the next state `s'`:

```
step_ok  <=>  s |= pre  and  s --action--> s'  and  s' |= post
```

If `pre` already holds and `post` already holds, the step can be skipped. If
`pre` holds but `post` does not after dispatch, that is a bug or a failed
grounding, not a reason to re-plan the whole task. This is exactly the
dispatch/effect split the engine already preserves.

## What the primary sources say

- **WebTestPilot** (Teoh et al., arXiv 2602.11724) parses a natural-language
  requirement into steps `(condition_NL, action_NL, expectation_NL)`, symbolizes
  GUI elements, infers pre/postcondition predicates, and reports **99% task
  completion, 96% precision and 96% recall** on a bug-injected benchmark
  (+70 precision, +27 recall over the best baseline). The important part is not
  the score; it is that the oracle is a predicate over symbolized elements, not
  a model opinion.
- **ContractSkill** (Lu et al., arXiv 2603.20340) turns a skill into
  `(goal, preconditions, ordered steps, postconditions, recovery, terminate)`
  with a deterministic verifier and structured error codes: `NOT_FOUND`,
  `WRONG_STATE`, `ASSERT_FAIL`, `LOOP_TIMEOUT`, `INPUT_INVALID`. Selectors are
  resolved on the current accessibility/DOM snapshot by role, visible text, and
  stable attributes, not persistent node ids. Local repair replaces full
  rewriting.
- **SeeAct** (Zheng et al., ICML 2024) shows grounding is the bottleneck:
  GPT-4V reaches **51.1%** online with oracle grounding, but only **37.8%** with
  the best automatic grounding; textual choices beat attribute matching and
  image annotation. Grounding, not planning, is where the reliability is lost.
- **WebLINX** (Lù et al., arXiv 2402.05930) prunes HTML with a retrieval-inspired
  ranker because models cannot read whole pages; fine-tuned models still
  struggle to generalize to unseen websites.
- **Soundness of NL test cases** (SCITEPRESS 2026/149807) treats NL tests as
  unsound: ambiguous instructions and agent behaviour can produce false
  failures. It injects a `readiness` check before each action and returns
  `inconclusive` when the environment is unreliable, instead of a false fail.
- **WebRISE** (arXiv 2606.03220) models an interaction contract graph of stable
  states, intent transitions, DOM/visual predicates, and a replay cache;
  transient loading/toast states are attached to transitions, not modeled as
  states.
- **HxAgent** (arXiv 2504.14336) uses short-term state/action memory and
  long-term experience to generate action sequences, reaching **87% exact** and
  **93% prefix** match on multi-step web tasks. History helps, but the plan is
  still the backbone.
- Industry practice mirrors this: Playwright's planner/generator/healer, WebQA
  Agent's YAML `action` + `verify` run mode with snapshots, and Hercules'
  contract/plan with strict verdicts. The common shape is *plan first, execute,
  verify, repair locally*.

## Where the wins are

### 1. Plan compilation

Compile the test script once into typed steps:

```json
{
  "id": "checkout-guest",
  "steps": [
    {"intent": "open the product page", "action": "navigate",
     "pre": {"url_contains": "/product/"}, "post": {"visible": "Add to cart"}},
    {"intent": "add the item", "action": "click",
     "target": {"role": "button", "name": "Add to cart"},
     "post": {"text_contains": "added"}}
  ]
}
```

The plan removes the "what next" model call. The model is needed only when a
target is ambiguous or a postcondition fails.

### 2. Symbolic target resolution

Resolve `{role, name, region, near}` against the current projection, not a CSS
selector. Rank candidates by material context: visible, enabled, in the expected
region, nearest to the expected label. If none match, return `NOT_FOUND` with
the observed candidates and the coverage ledger; do not invent a click.

This is the same material-context validation the engine already does; the plan
just makes the query explicit and typed.

### 3. Step-scoped observation

Deliver only what the step needs: the target candidates, the current page
identity, the last step's effect, and the expected postcondition. Not the whole
page. In information terms, the observation should be the minimal sufficient
statistic for the next decision, under a token budget.

A practical budget: 1–3 KB per step, not 10–50 KB. The current LF5 run shows why:
a 17.8 KB entity response cost 13.8 s of model time; the page map itself was not
the problem.

### 4. Deterministic oracle and structured errors

After dispatch, compare the expected postcondition with the state diff:

- control state (`checked`, `selected`, `value`, `expanded`) changed as expected;
- expected text/URL/region appeared;
- nothing changed → `ASSERT_FAIL` or `inconclusive`, with the observed diff.

The verifier must be deterministic and local. The model does not grade its own
work. This is the direction already started in #108 (`control_delta`).

### 5. Replay and a bounded site model

For repeated suites, cache the verified trajectory and the page map keyed by
origin + page fingerprint + document epoch. On the next run, replay the steps;
if a fingerprint or a material fact changed, fall back to live capture and
re-resolve. A warm start saves capture and grounding, without claiming stale
state is fresh.

This is where a *site model* is legitimate: a versioned artifact produced by
runs, with invalidation, not a crawler that silently serves old pages. It also
gives a real workload for succinct indexes: many pages, many controls, queries
by role/name/region. But only after the corpus exists.

### 6. Targeted prefetch, not a full crawler

If the plan names the next route or the current page exposes the next link,
prefetch that one page in the background, with URL + hash + time, and use it
only after validation. Count the background CPU/time/network in the report. A
full-site crawl is low ROI for 5–15 step scripts and high risk for freshness,
auth, and fairness.

## What browser-state already has

- A canonical, coverage-aware state with unknown/freshness/omission reasons.
- Material action validation and dispatch/effect separation.
- A deterministic projection and stable refs within an epoch.
- Effect verification for stateful controls (#108).
- Batch actions and batch reads (#97, #109).
- Section and definition context for terms (#105, #110).

Missing for the QA setting:

- a typed plan artifact and a compiler from the test script;
- a step-scoped observation view (target candidates + expected postcondition);
- a deterministic step verifier with structured error codes;
- a replay cache keyed by page fingerprint;
- a per-step budget and a report that separates agent time from background work.

## Proposed spike

A harness/eval-only runner, outside `crates/`:

1. Take 3 task families with 5–10 steps each: a read-only lookup, a form with a
   late result, and a multi-page selection. Scripts are semantic, no selectors.
2. Compile each step to `(pre, action, target, post)`.
3. Execute: resolve target from the current state, act, verify postcondition,
   skip a step whose post already holds, stop on `unknown` without retry.
4. Deliver a step-scoped view; record bytes/tokens per step.
5. Replay the same script with a page-fingerprint cache and a staleness test
   (mutate one page between runs).

Gates:

- 100% of steps with a deterministic verdict; no false pass when the page is
  mutated;
- calls and tokens per step measured against the free-form agent and browse;
- `inconclusive` for an unreliable environment, not a false fail;
- stale cache always falls back to live capture;
- no site names, selectors, or test ids in `crates/`.

Negative cases to include: ambiguous target (two "Submit" buttons), missing
target, disabled target, late content, stale cached page, auth wall, and a plan
step whose expected postcondition is already true.

## Risks

- **Unsound NL tests.** The script itself may be ambiguous; the system must say
  `inconclusive`, not guess. This is the soundness paper's point.
- **Overfitting.** Semantic role/name is general; test ids and CSS selectors are
  not. The plan must not smuggle site-specific selectors into the product.
- **Stale site model.** Fingerprints and epochs are mandatory; a cache without
  invalidation is a correctness bug.
- **Fairness.** If the plan is given to the agent, the comparison is no longer
  open-ended browsing. Report it as a separate QA setting, with the plan as
  input, and count background work.
- **Grounding remains hard.** SeeAct's gap between oracle and automatic
  grounding is the real risk; a plan does not remove it.

## References

- Teoh et al., *WebTestPilot*, arXiv:2602.11724.
- Lu et al., *ContractSkill*, arXiv:2603.20340.
- Zheng et al., *GPT-4V(ision) is a Generalist Web Agent, if Grounded*, ICML 2024,
  arXiv:2401.01614.
- Lù et al., *WebLINX*, arXiv:2402.05930.
- *On the Soundness and Consistency of LLM Agents for Executing Test Cases
  Written in Natural Language*, SCITEPRESS 2026/149807.
- *WebRISE*, arXiv:2606.03220.
- *HxAgent*, arXiv:2504.14336.
- Playwright test agents; WebQA Agent run mode; Hercules QA engine (industry
  practice).
