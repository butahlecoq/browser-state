# Live selection evidence on QA-ZH (#226)

Clean run `c102f1a`, before the separate network wait fix (#228).
Same `qa-zh-v1` inventory, full capture, `opencode-go/deepseek-v4.1-flash`
and local allowlist-patched browse relay as the
[prior run](content-changes-2026-12-13.md). Suite SHA-256:
`cdb3db8d46320e56a4c8fafdb1615922ef97f0cfd37bcdd14d90930c2f8e207f`.
All six cells passed the independent `qa_release.check_cell` replay,
including exact answers and retained page evidence. Complete usage in
each cell. No pooling with release tasks.

| Task | Arm | Wall ms | Recorded tokens | Calls | Steps | Eval | Adjacent reads | Tool errors |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| ZH1 | state | 76221 | 19688 | 12 | 11 | 0 | 2 | 1 |
| ZH1 | browse | 48982 | 38402 | 12 | 13 | 3 | 2 | 0 |
| ZH2 | state | 33449 | 21353 | 8 | 7 | 0 | 1 | 0 |
| ZH2 | browse | 49209 | 40046 | 15 | 16 | 5 | 3 | 1 |
| ZH3 | state | 54824 | 27672 | 16 | 15 | 3 | 3 | 1 |
| ZH3 | browse | 57874 | 37987 | 13 | 14 | 2 | 3 | 2 |

On ZH2, both route selections returned a satisfied value predicate and
the corresponding IPv4 or IPv6 label. State used zero evals (previously
three), seven completed model steps (previously eleven), and one adjacent
read (previously two). On ZH3 both version selections were verified, but
state used two evals before its first attempted edit and one after editing.
ZH3 took 15 steps vs 12 previously. Both ZH1 and ZH3 had a rejected tool
input. Independent live Chromium probes confirmed the route and version
values and labels against `selectedOptions`.

Across the three tasks, state used 68,713 recorded tokens vs browse
116,435, 33 vs 43 completed steps, 36 vs 40 calls and 6 vs 8 immediate
follow-up reads. State lost on total time (164.494 vs 156.065 s).
Against the prior state run, evals fell from 6 to 3, but elapsed time
rose from 145.296 s. A single paired run on one origin cannot establish
a causal speedup. Recorded tokens exclude cache reads. Steps and tool
calls are not provider request counts.
