# Rendered content after actions — QA-ZH, issue #224

The [previous run](action-context-2026-12-13.md) and both runs below use
the same frozen `qa-zh-v1` inventory (SHA-256
`cdb3db8d46320e56a4c8fafdb1615922ef97f0cfd37bcdd14d90930c2f8e207f`),
full capture, `opencode-go/deepseek-v4.1-flash` and the local browse relay
with its origin allowlist patch. Both new manifests were clean. Every
cell passed `qa_release.check_cell` (exact answer plus retained state)
and had complete usage. No release-suite pooling. One origin, one agent
run per cell per revision; timing differences are descriptive only.

Recorded tokens exclude cache reads. Steps are completed model steps,
not provider requests. Reads count actions immediately followed by a
read under `qa_release.costs`; eval counts all eval calls, including reads
not adjacent to actions. Errors are tool errors, not failed tasks.

| Revision | Task | Arm | Wall ms | Tokens | Calls | Steps | Eval | Reads | Errors |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|
| 59f81ea | ZH1 | state | 45009 | 16971 | 12 | 11 | 0 | 2 | 1 |
| 59f81ea | ZH1 | browse | 51011 | 34043 | 12 | 13 | 7 | 2 | 1 |
| 59f81ea | ZH2 | state | 57775 | 24269 | 12 | 12 | 2 | 2 | 0 |
| 59f81ea | ZH2 | browse | 74463 | 48273 | 17 | 18 | 11 | 2 | 1 |
| 59f81ea | ZH3 | state | 50180 | 24774 | 12 | 11 | 2 | 2 | 0 |
| 59f81ea | ZH3 | browse | 121584 | 40935 | 22 | 23 | 11 | 2 | 0 |
| 3c3c72c | ZH1 | state | 65643 | 27935 | 13 | 12 | 2 | 2 | 0 |
| 3c3c72c | ZH1 | browse | 36298 | 34036 | 10 | 11 | 3 | 2 | 0 |
| 3c3c72c | ZH2 | state | 38793 | 22360 | 11 | 11 | 3 | 2 | 0 |
| 3c3c72c | ZH2 | browse | 45307 | 37351 | 14 | 15 | 8 | 2 | 1 |
| 3c3c72c | ZH3 | state | 40860 | 28009 | 14 | 12 | 1 | 3 | 1 |
| 3c3c72c | ZH3 | browse | 48300 | 35853 | 12 | 13 | 6 | 2 | 0 |

The first run passed despite a presentation defect: whitespace-only
nodes between formatted spans disappeared, joining separate suite names.
The second revision preserves separators. A Chromium regression covers a
space and zero-width newline inside a clipped preview. A direct live MCP
probe confirmed the separated suite names on the real page.

On the final run ZH1 produced row excerpts, ZH2 produced four command
excerpts with five more omitted per selection, and ZH3 produced three
160-scalar previews. ZH2 still used three evals. ZH3 used one instead of
three in the previous baseline, but also hit a rejected operation override.
Across state tasks, adjacent reads went from 8 to 7, evals from 7 to 6,
steps from 36 to 35 and calls from 36 to 38. Recorded tokens increased
from 77,697 to 78,304. This does not establish a general reduction in work.

State vs browse wall time was 152.964 vs 247.058 s on the first revision,
then 145.296 vs 129.905 s on the final revision. On the final revision
ZH1 alone cost state 29.345 s more, outweighing its ZH2 and ZH3 savings.
Final recorded tokens were 78,304 vs 107,240; steps 35 vs 39.
