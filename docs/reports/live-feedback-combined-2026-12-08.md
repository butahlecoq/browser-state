# Fresh paired matrix: 11 tasks, current binary

Tracked in #93/#94. Date 2026-12-08.
Supersedes the earlier 6-task baseline for current status, because the state
binary changed (LF5 transport fix). Do not compare cell-for-cell with it.

## Result

## Расшифровка обозначений

Идентификаторы в таблицах — машинные ключи из
`benchmarks/tasks/live-feedback-v1.json` и
`benchmarks/tasks/live-feedback-actions-v1.json`. Ниже они переведены в
человеческий вид.

| Ключ | Что это на самом деле |
|---|---|
| LF1 | Документация Python 3.13, страница `tomllib`: найти `load`, `loads` и `TOMLDecodeError` |
| LF2 | MDN, статья о статусе HTTP 429: код, название статуса и заголовок `Retry-After` |
| LF3 | FTP-архив Ensembl, релиз 101: выбрать основной файл аннотации, а не abinitio |
| LF4 | Документация PostgreSQL 17: три строки таблицы агрегатных функций `bit_and`, `bit_or`, `bit_xor` |
| LF5 | Документация Rust 1.85, страница `Vec` (около 35 тысяч узлов): методы `push`, `pop`, `len` |
| LF6 | Википедия, список высочайших гор: названия первых трёх в таблице |
| HF1 | Демо-страница `the-internet.herokuapp.com/dynamic_loading/2`: контент появляется после клика по Start |
| HF2 | Демо-страница `.../inputs`: вписать 42 в числовое поле |
| HF3 | Демо-страница `.../dropdown`: выбрать «Option 2» |
| HF4 | Демо-страница `.../checkboxes`: сделать первый чекбокс отмеченным |
| HF5 | Демо-страница `.../login`: войти демонстрационным аккаунтом, получить сообщение об успехе |

«State» в таблицах — наш сервер browser-state, «browse» — OpenCode browse.


**11/11 for both arms.** Browser-state and OpenCode browse each completed every
task in the combined suite: six read-only real-site tasks and five interactive
tasks. No task failed for either arm.

| Task | State | Browse | Wall, s (state/browse) | Recorded tokens, k |
|---|---|---|---:|---:|
| LF1 Python | Pass | Pass | 18.7 / 24.6 | 20.8 / 18.7 |
| LF2 MDN | Pass | Pass | 27.3 / 25.8 | 30.1 / 18.4 |
| LF3 Ensembl | Pass | Pass | 23.5 / 23.6 | 26.6 / 20.9 |
| LF4 PostgreSQL | Pass | Pass | 21.9 / 21.4 | 10.0 / 17.4 |
| LF5 Rust (35k nodes) | Pass | Pass | 89.7 / 27.5 | 78.6 / 18.5 |
| LF6 Wikipedia | Pass | Pass | 26.0 / 23.2 | 11.3 / 17.4 |
| HF1 late content | Pass | Pass | 89.4 / 29.3 | 25.3 / 16.8 |
| HF2 number field | Pass | Pass | 30.1 / 20.5 | 10.2 / 16.5 |
| HF3 dropdown | Pass | Pass | 93.6 / 15.0 | 24.3 / 16.9 |
| HF4 checkbox | Pass | Pass | 10.5 / 17.5 | 7.0 / 16.3 |
| HF5 demo login | Pass | Pass | 88.5 / 42.1 | 29.8 / 18.0 |

### Totals across 11 cells per arm

| Metric | State | Browse | Ratio |
|---|---:|---:|---:|
| Wall time | 519.1 s | 270.6 s | 1.92× |
| Recorded non-cache tokens | 273,966 | 195,793 | 1.40× |
| Tool calls including errors | 86 | 58 | 1.48× |

So on this suite the two arms have **equal completion**, and browser-state is
**slower and heavier**. Equal success is not parity of efficiency.

## What changed since the last matrix

- **LF5 now passes.** The earlier failure was our transport, not the site: the
  full AX tree is a 19 MB message and tungstenite defaulted to 16 MiB. The
  ceiling is now 128 MiB with a local 20 MiB regression test.
- **Interactive coverage exists.** HF1–HF5 exercise late content, a number
  input, a dropdown, a checkbox and a demo login that navigates to `/secure`.
  The oracle scores post-action state on any page of the same origin.

## Provenance and honesty notes

The matrix is assembled from three fresh series under one task set:

- series 1: LF1–LF6, HF1, HF2 (first attempts);
- series 2: HF3, HF5 after the reporting format was made unambiguous;
- series 4: HF4 after the same clarification plus an extractor fix.

HF3 and HF4 were **not** retried to obtain success. Their first attempts
performed the action correctly (the retained evidence showed dropdown value `2`
and checkbox `checked=true`) but the tasks accepted only one reporting form
(`2` vs `Option 2`, `true` vs `checked`), and the extractor called
`.match`/`.slice` on a boolean attribute. Those are evaluator and task-spec
defects; both are fixed and the tasks re-run as a new series.

HF4's first run is also where the boolean extractor bug surfaced as `invalid`;
that cell was unstarted for browse, so the batch aborted and was re-run.

## Open findings

- The ~90 s state wall on LF5, HF1, HF3 and HF5 is a repeated pattern, not noise.
  It is unverified; the likely candidates are repeated large AX capture or an
  observation/wait retry path. It should be diagnosed before any efficiency
  claim.
- One attempt per cell, one series, one machine: no confidence interval.
- Browse uses the official unpacked extension and a locally patched relay, and
  both arms share a dedicated Chromium; not a fresh-context comparison.
- Interactive coverage is five demo-form tasks; it is not general form or
  checkout coverage, and no real account, payment or personal data was used.

## Reproduce

```sh
python3 benchmarks/runners/live_feedback.py preflight \
  --suite benchmarks/tasks/live-feedback-combined-v2.json --out NEW_DIR
python3 benchmarks/runners/live_feedback.py run \
  --suite benchmarks/tasks/live-feedback-combined-v2.json --out NEW_DIR
```

Curated: `benchmarks/results/live-feedback-combined-v2-assembled/` with a
per-cell `series` field and raw SHA/size receipts. Originals stay local.
