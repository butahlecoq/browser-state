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
