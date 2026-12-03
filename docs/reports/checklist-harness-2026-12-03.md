# Checklist harness: theory, patterns, and an AB1 test

Issue: [#72 S6.42](https://github.com/butahlecoq/browser-state/issues/72)

## Why a checklist is not just a prompt

The AB1 failures are coverage/planning failures, not missing table rows. The
model can read KSEA rows and still answer 3/28 because it does not maintain a
complete per-year view, or it lands on KBFI.

Agent-harness practice treats the plan as **state**, not a one-off instruction:
the agent writes a todo list, the harness stores it, and the remaining items are
re-injected into context on later turns. Relevant patterns:

- AssistantBench SPA: planning component plus a memory buffer
  (<https://arxiv.org/html/2407.15711>).
- Todo-list-driven agent: author `todo.md`, re-inject the remaining plan
  (<https://agentpatternscatalog.github.io/patterns/patterns/todo-list-driven-agent.html>).
- Microsoft Agent Framework harness: session-backed todo tools and plan/execute
  modes (<https://learn.microsoft.com/en-us/agent-framework/concepts/harness>).
- Vercel todo tool: in-memory list with pending/in_progress/completed
  (<https://vercel.com/academy/build-ai-agent-harness/todo-tool>).

A prompt-only checklist is easy to ignore. Re-injection makes it durable; a hard
plan-first gate makes it non-optional.

## What landed

`state_plan` is an in-memory MCP tool:

- `set` with items `{id?, text, status}`;
- `update` one id;
- `clear`;
- `show`.

Statuses are `pending`, `in_progress`, and `done`. The current plan is attached
to every observe/navigate/expand/entities/read/act response. When no plan
exists, the response carries a short `plan_hint`. Plan state never changes
`state_id`, `observation_id`, entity ids, or action ids.

Tests cover set/update/clear and reinjection into `state_observe`.

## AB1 with the checklist

A clean AB1 attempt with the new tool was run. The model did **not** call
`state_plan`; it navigated to KBFI, used `state_entities`/`state_expand`, and
answered `0%`. A second attempt with the `plan_hint` in every observation also
made no `state_plan` calls and answered `0%` after ending on KBFI.

Raw record: `docs/reports/ab1-plan-2026-12-03.json`.

This is the important result: **a soft checklist in the tool surface is not
enough.** The model ignores it under its current policy. Making the checklist
mandatory would require a hard gate, for example:

- start in plan mode and refuse `state_navigate` until a plan exists; or
- require a `state_submit` answer tool that rejects while `remaining > 0`.

Both change global behavior. They are a separate, opt-in harness mode, not a
default.

## Why browser-state is not a panacea

Browser-state answers “what is on the page and what can I act on” with less cost
and better grounding. It does not answer:

- which of several matching stations the task means (KBFI vs KSEA);
- which pages/years must be covered before an answer is admissible;
- how to aggregate values across those pages.

Those are planner/memory questions. The state surface can make the right answer
cheap to read; it cannot decide that the answer is incomplete. That is why AB1
can be read correctly and still answered wrongly.

## Decision harness

The bounded decision-picker B1 remains successful with the new state: 7 actions,
97.5 s, 108,164 tokens, district Ginza page
(`docs/reports/decision-b1-fields-2026-12-03.json`). The bounded harness is not
the AB1 blocker either.

## Next

- Try an **opt-in plan-first mode** (hard gate) on AB1 and AB2; keep the default
  mode unchanged.
- Or require `state_submit` with `remaining == 0` in a separate arm.
- Do not add a Wunderground selector or a KSEA branch.
