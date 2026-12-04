# Context management: browse, Browser Use, Anthropic

Issue: [#86 S6.56](https://github.com/butahlecoq/browser-state/issues/86)

The B1 token analysis shows the 200k is repeated observation/context, not task
evidence (`docs/reports/token-spend-2026-12-04.md`). This note compares how
mature agents manage that problem.

## Official browse: shape the observation, not the transcript

`anomalyco/browse` (current main, checked 2026-12-04) exposes context control in
the snapshot tool:

- `snapshot` is a compact outline, not the DOM; `maxItems` defaults to 80 and
  important items are kept first.
- It auto-scopes to an open modal, or to `<main>` when there is one, and tells
  the model how many landmarks/controls outside the scope are not shown.
- `interactive: true` lists only controls; `within` scopes to a ref/selector;
  `find` greps with context lines; `depth` and `frames` bound the tree.
- `diff: true` returns only `+`/`-` lines versus the previous snapshot of the
  same tab/document/options; `delta` falls back to a full snapshot.
- Refs stay stable while the element does, so the agent can act from a compact
  outline.

Browse does **not** compact the conversation; it gives the model tools to keep
each observation small and to request a slice (`find`, `within`, `diff`). This
matches our viewport-first idea: observation shaping, not transcript surgery.

Source: `anomalyco/browse`, `rust/crates/browse-page/src/snapshot.rs`,
`rust/crates/browse-page/src/schemas.rs`, `browse-relay/src/instructions.md`.

## Browser Use: offload state, then compact the transcript

The current Browser Use agent (main as of 2026-12-04) is a persistent Python
REPL plus Pydantic AI loop. Its context strategy:

- working data lives in REPL variables and files, so `finish_from_repl` can
  return it without rewriting the data into the model context;
- `max_context_chars` defaults to 4 characters per token of the model window;
  past 75% it compacts the history into a summary checkpoint;
- only the last two assistant/tool groups are kept after the checkpoint;
- old screenshots are pruned in batches (last two kept) and server-side
  compaction is used where the provider supports it;
- a summary checkpoint carries the task, state, completed actions, side
  effects, and source paths; Python variables/files persist;
- a delivery turn is reserved near the time/step budget;
- a separate judge evaluates the run.

This is the opposite emphasis: keep the tool state outside the prompt, and
summarize the conversation when it grows.

Sources: `browser-use` `browser_use/agent/loop.py` (`Compaction`,
`_prune_images`, `SUMMARY_PROMPT`, `CHECKPOINT`),
`browser_use/agent/service.py` (`max_context_chars`, `_compacted`).

## Anthropic: compaction, tool-result clearing, memory, subagents

Anthropic's context-engineering guidance frames context as a finite resource
with diminishing returns and "context rot":

- **Compaction**: summarize a long conversation into a high-fidelity checkpoint
  and continue; preserve decisions, unresolved bugs, and key facts; discard
  redundant tool output.
- **Tool-result clearing**: replace old re-fetchable tool results with a short
  placeholder, keep the tool-call record and the most recent few results. This
  is the safest light-touch compaction.
- **Structured note-taking / memory**: persist notes outside the window and
  read them back on demand.
- **Subagents**: isolate deep work in a clean context and return only a short
  summary.

Sources:
<https://www.anthropic.com/research/effective-context-engineering-for-ai-agents>,
<https://platform.claude.com/cookbook/tool-use-context-engineering-context-engineering-tools>,
<https://platform.claude.com/docs/en/build-with-claude/context-editing>.

## Comparison

| Concern | browse | Browser Use | browser-state today |
|---|---|---|---|
| Observation size | compact, scoped, find/within/diff | REPL returns small values | full compact + auto-expanded form (21–31k chars) |
| History growth | no built-in compaction | 75% threshold, summary checkpoint, last 2 groups | none |
| Tool results | agent chooses diff/find | REPL variables/files; images pruned | observations re-sent every turn |
| Memory | none beyond tabs/refs | REPL + checkpoint + files | optional `state_plan`, no compaction |
| Verification | none | separate judge | independent verifier |

## What to adopt

### 1. Observation shaping (first)

- viewport/main-first delivery with an explicit **offscreen index** (counts,
  headings, regions above/below);
- `find`/`within`/`diff` equivalents over the stored state;
- cap the default action surface at 24–32; expand the form/calendar only on
  demand;
- never auto-expand a 220-action calendar on every turn.

### 2. Conversation compaction (second)

- trigger on turns or characters, not bytes of one observation;
- keep the last 2–3 tool groups and a checkpoint containing the task, plan,
  evidence ledger, result values, and unresolved questions;
- clear old observations/tool results that can be re-read with
  `state_entities`/`state_expand`; keep the call record and a placeholder;
- count cache-read and compaction/judge calls in the token report.

### 3. External memory (already partly present)

- `state_plan` is the right direction; make the plan and evidence ledger
  survive compaction;
- do not put page facts in memory when they can be re-read from state; store
  references and conclusions.

### 4. Subagents (later)

- a multi-page extraction subagent could return a short evidence table and keep
  its full browsing context out of the main loop;
- not the first move; observation shaping and compaction are cheaper.

## Why not only viewport

Pure viewport is lossy. browse itself auto-scopes but explicitly reports what is
outside the scope; Browser Use keeps state outside the prompt and compacts
rather than hiding the page. browser-state should do the same: **small
observation + offscreen index + re-read on demand**, not blindness.

## Next experiment

1. Add `state_observe scope=viewport|main` with offscreen counts and no
   auto-expanded form; measure B1/AB1 at 240 s and 600 s.
2. Add a conversation checkpoint at a turn/char threshold; keep plan/evidence
   and the last two observations; clear older re-fetchable observations.
3. Compare success, wall time, reported tokens, cache read, and number of
   expansions—not bytes alone.

Keep full state and full observations available as the fallback.
