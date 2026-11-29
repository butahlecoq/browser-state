# Use OpenCode sessions as the live agent harness

- **Status:** accepted
- **Date:** 2026-11-29
- **Issues:** #31, #33, #35

Live H4/H5 need a real model, fresh history per attempt, and explicit token
accounting. We will run each attempt as one fresh OpenCode session on
`opencode-go/deepseek-v4.1-flash`, using a pinned tool-free agent and a
prompt-only JSON decision protocol. The model sees the task goal and the
projected observation, never the oracle, reset check, or raw browser tools.

Alternatives were an in-process provider client (more code, provider-specific),
an MCP tool loop (more realistic, but the tool surface would become another
experimental variable), and raw browser tools (would confound projection with
tool use). OpenCode sessions already provide model routing, session isolation,
and token events, and the harness can be replaced without changing the engine.

Consequences: the live harness depends on the OpenCode CLI and its background
service; a session's global configuration must be isolated by using a dedicated
workspace; and tool-use behavior is not measured in this series.
