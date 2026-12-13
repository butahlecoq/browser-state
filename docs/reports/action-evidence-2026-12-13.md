# M2 — evidence after one action

Issue #201. Compared `5224a7a` and this change in Chromium 155 over stdio,
using the debug `state-harness` binary. No model or live-site runs.

For each case, navigate to an inline document containing a button followed
by an input labelled Field, initially `old`. Use its fill action with
`value="new"`, `compact=true`, `cap=1`. The returned sample contains the
button, not Field. The second page has `oninput="this.value='other'"`.
The diagnostic needs the current value: if absent from the action response,
read the field from the stored state (fixed fixture, stable entity order).
Sizes are compact UTF-8 JSON bytes of the decoded action result, excluding
JSON-RPC framing and any subsequent read.

| Final property | Baseline effect | M2 effect | Extra state reads before → after | Result bytes before → after |
|---|---|---|---|---|
| new | satisfied | satisfied | 1 → 0 | 2281 → 2533 |
| other | satisfied | unsatisfied | 1 → 0 | 2326 → 2582 |

The extra bytes include observation IDs, coverage and source. There is
no added capture. The two avoided calls were stored reads, not browser
round trips. This does not predict model call counts or elapsed time.

Run the corresponding HTTP-fixture regression:

```sh
.agents/skills/verify-browser-state/verify drive compact_fill_reports_the_actual_value_without_a_follow_up_read
```

The real delayed-content and checkbox scenarios also exercise changes
without a requested postcondition. Mock MCP tests cover unrelated navigation,
unobserved scope, a replaced node, Unicode truncation after comparison,
lost dispatch response and failed capture. Retry composition remains under
`.agents/skills/verify-mcp-retry/check`.
