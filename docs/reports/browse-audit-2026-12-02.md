# Browse native-arm audit — 2026-12-02

Issue: [#51 S6.21](https://github.com/butahlecoq/browser-state/issues/51)

This is an audit of the external `@opencode/browse` package used as the native
arm of the B1 comparison. It is not a task result and it does not change the
`browser_state` contract.

## Version and surface

- Package: `@opencode/browse` **0.1.5**.
- Launcher: `dist/cli.mjs`, which finds and runs the native
  `@opencode/browse-linux-x64` binary.
- Relay: `0.1.5`, protocol version `3`, endpoint `http://127.0.0.1:19988`.
- Paired Chromium was relaunched headless with the desktop UA
  `Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/155.0.0.0 Safari/537.36`
  and the existing profile `/tmp/browse-profile-key-1796034493` plus the
  extension in `/tmp/browse-ext`. `browse status` then reported
  `connected: true`, `pairingState: "connected"`.

`browse mcp` advertises **three** MCP tools, not a per-action tool set:

| Tool | Purpose |
|---|---|
| `execute` | Run JavaScript in a sandbox; `page` is a Playwright-style page, `snapshot()`/`ref()` are browser tools, `browse.<tool>(...)` reaches every CLI tool. |
| `status` | Relay, browsers, pairing, tabs. |
| `tabs` | List, open, close, and name tabs; the `tab` handle for `execute`. |

There is **no** `snapshot`, `click`, `fill`, `navigate`, or `eval` MCP tool.
The old native-arm instrumentation that counted `browse_click`, `browse_fill`,
`browse_snapshot`, and `browse_navigate` was measuring tools that do not exist
in this package. Only `browse_execute` (and `browse_tabs`/`browse_status`)
can appear. One `browse_execute` can perform several page actions, so a native
"action" is not the same unit as one `browser_state_state_act`.

## Reproduced behaviour on the B1 root

1. `browse navigate https://www.booking.com` returned the live page, HTTP 200,
   desktop UA. The search form exists and is visible:
   `input[name=ss]`, the date button, the traveller button, and a visible
   `Search` button were all found with `browse eval`.
2. The default snapshot was **2,393 bytes / 80 lines** and contained only
   `group`/`heading` labels from the page's promotional and destination
   sections. It contained **no `[ref=...]` lines** and no search form.
3. `snapshot --interactive` produced the **identical 80-line output**. On a
   small local page (`h1`, `p`, `button`, `a`, `input`) the flag correctly
   dropped the paragraph but kept the heading and the controls, so the flag
   works on simple pages; on the B1 root it does not recover the controls.
4. `snapshot --find=Search` returned `No snapshot lines matched "Search"`.
   `--find` searches the already-truncated outline, so it cannot reach the
   search form that the truncation omitted.
5. `snapshot --within='[aria-label="Search properties"]'` recovered the form
   with refs: combobox, dates, travellers, `Search` button, work-trip checkbox.
6. `snapshot --maxItems=200` showed refs and more headings, but the search form
   was still absent. The page has a visible promotional/sign-in dialog; the
   tool auto-scopes to it and fills the outline with that dialog's content.
7. A snapshot scoped to the dialog
   (`--within='[aria-label="Black Friday Deals are live"]'`) timed out after
   10 s. The close control (`Dismiss sign-in info.`) only appears near item
   199 of the 200-item outline, so a normal 80-item observation cannot see it.

## CLI parsing defects observed

The value-taking options documented as `--name <value>` require an equals sign
in this build:

- `--maxItems 200` → `browse: --maxItems needs a value`
- `--maxItems=200` → works
- `--find Search` / `--context 1` / `--code '...'` → `needs a value`
- `--find=Search` / `--code='...'` → works

Boolean flags such as `--interactive` work without a value. This is a CLI
usability defect; it does not affect the MCP JSON surface.

## Consequences for the comparison

- The native arm is a **JavaScript code-execution** arm, not a structured
  browser-action arm. The prompt must say so, and the tool names must be
  `browse_execute`, `browse_tabs`, and `browse_status`.
- An 80-line default snapshot can omit the only control a shallow search task
  needs, while consuming the budget on non-interactive groups. A native agent
  must pass `interactive`, a larger `maxItems`, or a `within` scope; the
  default path is not equivalent to `state_observe`.
- The previous native result (`0/3`, 35–42 "actions") cannot be read as 35–42
  page actions. It is at best a count of `browse_execute` calls, each of which
  may contain several page actions. It stays a native-surface result and is
  never merged with the state result.

`scripts/live_compare.py` now describes the `execute` surface, counts
`browse_execute` separately from page actions, and records the estimate caveat.
This audit does not change the `browser_state` contract; the state-arm changes
in the same push come from #48.
