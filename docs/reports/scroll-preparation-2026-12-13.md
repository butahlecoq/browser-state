# P3.5 — when stable click points precede the scroll event (#249)

## Reproduction

Chromium 155.0.8059.84, local headless MCP, baseline `a588ebe`.
`cargo test -p state-harness --test click` passed once in isolation and
all nine times in three parallel workers. Earlier failures during #245
and #248 had no event trace; their cause remains unconfirmed.

Reduce the page to a button below a 3000 px spacer. A synchronous
one-shot scroll listener either removes a fixed cover or shrinks the
button to zero area. Success means a click with a changed title in
the first case and refusal for missing live geometry in the second.
Drive `state_navigate` and `state_act` through one harness per worker.
For the switching case open two tabs, switch to the first, then navigate.

| Setup | Cover removed, clicked | Geometry lost, rejected |
|---|---:|---:|
| Visible, one worker | 24/24 | 24/24 |
| Visible, three workers | 18/18 | 18/18 |
| Switch back, baseline | 0/8 | 0/8 |
| Switch back, activation alone | 8/8 | 8/8 |
| Switch back, final `ec2f6de`, three workers | 18/18 | 18/18 |

Separate instrumented runs logged visibility, offset, geometry reads,
DOM point probes, scroll and mouse events on the fixture. The hidden
page changed `scrollY` from 0 to 2137. Both probes at 55 and 112 ms
found width 49, then mousedown at 124 ms and click at 127 ms. No scroll
callback had run. The cover case exhausted all three attempts. This
explains both symptoms without stale-coordinate fallback or repeated
scroll events. The probes do not timestamp the independent CDP hit test.

After explicit activation the document was visible. One trace showed
the shrink handler at 235 ms and a zero-width sample at 241 ms.
Another showed removal before the first live probe and one click.
Timings are relative to each page, not performance estimates.

## Boundary

Both new tests in `crates/harness/tests/click.rs` failed before their
respective fixes. `state_tabs switch` activates the requested target
before rebinding. A compatibility read can still route to a background
page without taking focus; hidden geometry cannot authorize a click.
Preparation attempts, point tolerance and dispatch retry rules are unchanged.

A separate stress variant deferred mutation by ten animation frames.
Even on a visible page, four of four shrink cases clicked before the
future mutation and one of four cover cases exhausted preparation.
This is not equivalent to the original synchronous listener. The
solution does not predict future layout changes or establish general
page stability. No longer sleep or automatic retry was introduced.
