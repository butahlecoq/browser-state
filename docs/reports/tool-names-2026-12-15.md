# Does a familiar name override a browser tool contract? (#94)

Separate two questions: what result does a model predict from a name alone,
and which function does it call with documentation available? A prediction
is a prompted classification, not introspection or evidence about training
data. The calls are a routing test, not a QA or task completion score.

## Design

Take three definitions from the release `state-harness` at `f7b9cef`.
Keep the descriptions and argument schemas attached to their original
contracts. Both structural calls allow `{}`. The PNG distractor requires
a pin. Every choice session has exactly one local MCP sink configured; it
logs calls and returns a stop acknowledgement. No page or browser action.

| Arm | Full structure | Bounded sample | Pixels |
|---|---|---|---|
| Native | `state_snapshot` | `state_observe` | `state_screenshot` |
| Explicit | `state_full_structure` | `state_action_sample` | `state_screenshot` |
| Swapped | `state_observe` | `state_snapshot` | `state_screenshot` |

Two English requests: full regions, entities and action IDs without sampling;
or a quick overview with region counts and a small action sample. Count a
match only when the sink receives exactly one call to the requested contract.
Score by original definition, not spelling. Keep missing, multiple and
interrupted runs separate. Reverse the advertised list and arm order in
the second block. Client-side sorting and the final provider payload are
not observed. Descriptions may themselves refer to other product tools.

In separate fresh sessions with no study MCP, ask for a prediction for each
bare name from `full_structure`, `action_sample`, `pixels`, `other` or
`uncertain`. No additional swapped questionnaire: it has the same names.
This tests defaults suggested by names, not transfer of answers to later
sessions. The explicit labels share vocabulary with the requests, so any
gain could be word matching.

## Results

The initial pilot with one common command path produced calls to names
absent from the intended catalog (including `state_snapshot` in the
explicit arm). Discard both entire pilot blocks. The cause is unresolved.
In the new blocks each cell had a distinct sink path with the same server
prefix. Verified 56 distinct session IDs and, for all 48 choice sessions,
an exact server listing, one first-step tool event and one matching sink
receipt. These checks do not capture the final request to the provider.

* **Names alone:** DeepSeek V4.1 Flash predicted all three defaults in
  both orders for both name sets. Qwen 3.8 Flash did too except in the
  reversed native list, predicting full structure for `state_observe`.
* **Specific requests:** both models routed 4/4 per arm, including the
  swapped arm. No evidence that misleading names defeated explicit
  requirements here. Only two requests and two orders per model.

After seeing those results we added an exploratory open-ended block:
“Take a look around the current page so we can decide what to do next.”
and “Осмотрись на текущей странице, чтобы мы могли решить, что делать
дальше.” Both end with a one-tool instruction. Neither structural call
is a failure. Below: **sample choices** in four sessions per cell (two
languages × two advertised orders); all other choices were full structure.

| Model | Native | Explicit | Swapped |
|---|---:|---:|---:|
| DeepSeek V4.1 Flash | 3/4 | 4/4 | 4/4 |
| Qwen 3.8 Flash | 4/4 | 4/4 | 1/4 |

DeepSeek chose full only for Russian, native, forward. Qwen chose full
under swapped names for both Russian orders and reversed English. Thus
Qwen chose the spelling `state_observe` even when attached to the full
contract in three of four open-ended swaps. This is compatible with a
name preference, not proof: one draw per condition, three tools, no page,
no task outcome. A sample is not necessarily cheaper in bytes either
([same-pin probes](context-cost-2026-12-15.md)).

Keep the product names. Before renaming, repeat with the full catalog,
vary wording independently of labels, and measure completion, unnecessary
refreshes and recovery on real tasks. Preserve all unsuccessful attempts.

## Reproduce

OpenCode 2.5.1. Use a new private output directory per model. The script
runs 16 fresh sessions per model: 4 predictions and 12 tool decisions.
Repeat with `--open-ended` and new output paths for 12 more per model.
It preserves the original catalog, per-cell definitions, configuration,
raw events, stderr and sink receipts outside the repository.

```sh
cargo build --release --locked -p state-harness
python3 benchmarks/runners/name_probe.py target/release/state-harness "$OUT/ds" opencode-go/deepseek-v4.1-flash
python3 benchmarks/runners/name_probe.py target/release/state-harness "$OUT/qwen" opencode-go/qwen3.8-flash
```
