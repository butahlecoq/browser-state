# Multilingual QA: controlled locale and interface changes

[#261](https://github.com/butahlecoq/browser-state/issues/261), independent
[`qa-i18n-v1`](../../benchmarks/tasks/qa-i18n-v1.json), frozen at `3845313`
with SHA-256 `bf069d97b27fe3673d398a8e7e6861a27fe2f99a5ab3bd36a2db512a869556c5`.
Product code unchanged from `fb2168f`. This is a new task inventory, not
an extension of the frozen release or QA-ZH denominator.

## What varies

Within each family keep English instructions, page version, operations,
response fields and grading constant. Change the UI locale and sample
drafts together. Compare Japanese, Korean, Spanish and Brazilian Portuguese
with English on both sites. Persian is Python-only: Django 5.2 returned
a localized 404 for Persian and Arabic in discovery. Persian includes a
zero-width non-joiner; the document does not declare RTL via `dir`, so this
is not a right-to-left layout test. No conclusion about prompt fluency,
regional network access or the population of sites in any language.

- **PY**: two identically labelled fields in upper and lower navigation.
  Leave different unsubmitted drafts, switch theme and read the synchronized
  lower selector's localized label and the tutorial heading.
- **DJ**: one field, a theme toggle instead of a select, draft replacement,
  explicit dark mode and the first section heading. Some controls, including
  the search placeholder, remain English on localized pages.

Each task has six steps. Credit requires exact values in one structured
answer and one complete retained page at the specified locale/version.
Fragments are immaterial; different paths or queries fail. A separate
post-run probe must still find the initial localized controls and heading.
The oracle checks the final state, not the path, intermediate theme, native
input mechanism or causation. The English extraction controls were checked
on changed live pages before freezing. No expected values or selectors
are passed to the agent.

## Paired locale control

**11/11 state, 10/11 Browse; 11/11 correct retained pages each.**
Browse's PY-ES answer contained all requested values and the correct URL
but added `decision: completed`. The fixed exact-key oracle rejected it.
No evidence of a language-specific page failure here. Both arms used
`eval` in every cell; this does not establish native-only completion.

One attempt per arm, alternating first arm by task, `opencode-go/deepseek-v4.1-flash`,
420 seconds, 60 turns, 1M recorded tokens per attempt. Dedicated Chromium
155, shared profile with resets, full capture. External Browse 0.3.1 used
the locally origin-allowlist-patched relay. Its separate OpenCode-identity
probe listed 26 tools; the neutral runner preflight is not a wire capture
of each agent's catalog. Harness SHA-256:
`69be98e7b72452e0ba0ad3a3f1212d7aaeb99ac5bfabf8930a4a7eec43248013`.

Cells: verdict / correct page / agent steps / MCP calls / eval calls /
recorded tokens (input + output + reasoning, excluding cache reads) /
wall seconds. Agent steps are not provider request counts.

| Task | State | Browse |
|---|---|---|
| PY-EN | pass / yes / 21 / 20 / 5 / 44981 / 97.921 | pass / yes / 18 / 17 / 6 / 39941 / 69.853 |
| PY-JA | pass / yes / 16 / 17 / 4 / 39117 / 74.091 | pass / yes / 17 / 19 / 8 / 40013 / 63.373 |
| PY-KO | pass / yes / 12 / 12 / 3 / 42924 / 58.014 | pass / yes / 20 / 19 / 6 / 40475 / 97.445 |
| PY-ES | pass / yes / 19 / 20 / 4 / 60319 / 103.580 | fail / yes / 19 / 19 / 8 / 44828 / 85.378 |
| PY-PT-BR | pass / yes / 13 / 15 / 5 / 43999 / 53.714 | pass / yes / 25 / 24 / 10 / 45245 / 111.008 |
| PY-FA | pass / yes / 13 / 13 / 4 / 38172 / 45.054 | pass / yes / 22 / 21 / 9 / 44984 / 83.294 |
| DJ-EN | pass / yes / 12 / 12 / 3 / 33694 / 45.993 | pass / yes / 14 / 13 / 1 / 32704 / 41.393 |
| DJ-JA | pass / yes / 14 / 14 / 5 / 42028 / 63.001 | pass / yes / 23 / 22 / 10 / 38457 / 76.556 |
| DJ-KO | pass / yes / 15 / 15 / 3 / 42913 / 61.867 | pass / yes / 16 / 17 / 5 / 35621 / 61.802 |
| DJ-ES | pass / yes / 13 / 15 / 3 / 39645 / 50.584 | pass / yes / 21 / 20 / 8 / 38553 / 74.940 |
| DJ-PT-BR | pass / yes / 14 / 14 / 5 / 33094 / 45.976 | pass / yes / 17 / 16 / 6 / 34285 / 64.266 |

State/Browse totals: 162/212 steps, 167/207 calls, 44/77 evals,
460,886/435,106 tokens, 699.795/829.308 seconds. Fewer steps and
lower total wall time accompanied higher token use. One paired block
cannot establish a causal speedup.

## Cross-domain transfer: five independent regional services

**5/5 state, 4/5 Browse. Both left 5/5 correct pages.** On Aparat the
Browse agent returned `حالت شب (on)` instead of the exact `حالت شب`.
The observed gap is answer fidelity, not a failed browser interaction.

[`qa-domains-v1`](../../benchmarks/tasks/qa-domains-v1.json), clean
`1c71b0a`, SHA-256 `6e8b87a83ca35498d39ab00fc2590cb64b9c9078cc4bd5cd2ec2d0316bbbc03f`.
Same binary, model, limits and alternating order as above. All five
changed-state extractors were checked separately in Chromium before
freezing. All sources admitted, ten valid attempts, no recovery.
English instructions; each row changes language, site and mechanics
together. Each required a complete retained page and exact answer,
including the cited result query for finance and recipes. Intermediate
steps are not scored. Column order as above.

| Service and scenario | State | Browse |
|---|---|---|
| Jorudan (JA): swap stations, set arrival time | pass / yes / 20 / 21 / 0 / 72080 / 86.105 | pass / yes / 31 / 30 / 12 / 46626 / 135.299 |
| Mobills (PT-BR): compound interest simulation | pass / yes / 13 / 13 / 1 / 40573 / 69.030 | pass / yes / 16 / 18 / 5 / 39979 / 67.829 |
| 10000recipe (KO): three filters and newest sort | pass / yes / 17 / 17 / 0 / 61491 / 74.884 | pass / yes / 18 / 17 / 9 / 38929 / 92.089 |
| Librería Desnivel (ES): dependent map filters | pass / yes / 16 / 15 / 3 / 30615 / 55.238 | pass / yes / 13 / 12 / 4 / 34953 / 50.574 |
| Aparat (FA, RTL): category, night mode and draft | pass / yes / 20 / 19 / 4 / 48717 / 104.487 | fail / yes / 20 / 19 / 7 / 39825 / 85.937 |

State/Browse totals: 86/98 steps, 85/96 MCP calls, 8/37 evals,
253,476/200,312 recorded tokens and 389.744/431.728 seconds.
State took less wall time on only two sites, rail and recipes, which
also account for most of its extra tokens. Neither speed nor language
effects can be isolated from one trial per site.

The state agent used no eval on rail or recipes. It read the result URL
on Mobills and inspected selects and values on Desnivel through eval.
On Aparat it also used a JavaScript click for night mode. Thus the same
product transferred across these five sites, but the block does not
demonstrate native-only interaction on every site or model-free replay.

## Independent read-only diagnostic

```sh
cargo build --locked -p state-harness
node benchmarks/runners/qa_material.mjs benchmarks/tasks/qa-i18n-v1.json
```

One managed Chromium per root, one compact navigation, inspect the private
inventory without dispatch. Count exact duplicates after dropping only the
ephemeral action and entity IDs. This is a sufficient collision test, not
a claim that all other targets are replayable.

| Family | Actions per page | Named fills | Fills with identical material including context |
|---|---:|---:|---:|
| PY, six locales | 325–327 | 12/12 | 12/12 |
| DJ, five locales | 259–262 | 5/5 | 0/5 |

Both PY fields have a name, but no distinguishing region or heading in
the recorded material. The ambiguity also occurs in English. A model can
choose different live IDs; replay cannot safely infer which was intended
from the shared identity alone. Do not select by first match or use
locale-specific rules. No QA actions, model calls or playback occurred
in this diagnostic.

## Independent Unicode input control

```sh
python3 benchmarks/runners/qa_unicode.py
```

In separate fresh managed Chromium profiles, used `state_navigate`,
`state_find(action="fill")` and an explicit ordered `state_act_batch`
on every draft field, without submitting. Same string everywhere:
precomposed and decomposed é, Japanese, Hangul, Persian with U+200C and
a supplementary-plane emoji. All **17/17** fills across **11/11** pages
were acknowledged and verified with the exact string. Separate CDP
extraction at stdin EOF matched the expected control values on all 11
original URLs. This is a primitive test without an agent. Using the same
string in both fields intentionally does not test distinguishing them,
theme changes, model answers or replay.
