# P3.2 — recovering from a stale state pin (#245)

In the [matched subset](post-roadmap-qa-2026-12-13.md), QA22 (eval)
and QA24 (act) each supplied a stale pin once. Both agents used a
corrected pin on the next call without an extra observation. No call
savings on those traces. A larger rejection can cost more tokens.

In Chromium, navigating between two pages reused the same click ID for
different buttons. The stale call returned an error with the **second**
page's action, state and observation (372 bytes of text). A separate
stored observation cost 1,463 bytes and agreed on observation ID.
The title remained unchanged. This measures context available in one
error, not an observed reduction in agent steps.

MCP tests cover all six pinned tools, missing and dirty records, partial
coverage and omitted actions. After freezing `9439bc8`, a failed-capture
guard was added: stale requests then receive only a refresh instruction.
A subsequent matching journal retry still reports unknown dispatch.
The workspace run after this addition failed once in the Chromium
scroll-overlay click fixture; the unchanged rerun passed, including
92 MCP tests and 38 scenarios.
