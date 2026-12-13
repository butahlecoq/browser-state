# План форка browse

Статус: план, 2026-12-12. Основание:
[ADR 0005](adr/0005-one-engine-browse-fork.md). Цель — одна кодовая база, где
state-ядро является основой, а browse-поверхность — совместимым краем.

> [Аудит 2026-12-13](reports/browse-parity-2026-12-13.ru.md): ниже описан
> целевой форк. В текущем бинарнике `Executor` использует `BrowserAdapter`
> и прямой CDP. До переноса требуется решить, кому принадлежат вкладки,
> подготовка ввода, отправка и обработка неопределённого результата.

## Что берём из browse

Проверено по `anomalyco/browse` (клон 2026-12-12):

- `rust/crates/browse-core` — `TabDriver`, `Browser`, `RemoteRef`, `FrameId`,
  `ToolContext`; протокол-агностик.
- `rust/crates/browse-page`:
  - `input.rs`, `human.rs` — клики/ввод/actionability;
  - `navigation.rs`, `aftermath.rs`, `settle.rs` — навигация и ожидания;
  - `upload.rs`, `emulate.rs`, `challenge.rs`, `webmcp.rs`;
  - `page.rs` — `TabPage`, `Element`, транзиентные refs.
- `rust/crates/browse-relay`, расширение (`src/background`), handoff.
- `execute`-песочница и запись вызовов на границе инструментов.

Не переписываем заново: это готовый браузерный shell и источник совместимости.

## Что заменяем

`rust/crates/browse-page/src/snapshot.rs` и `state.rs` сейчас владеют
ref-моделью. В форке они становятся адаптером к нашему state-ядру:

1. `capture` из `browse-core`/CDP отдаёт DOMSnapshot/AX/layout в
   `state-core::builder::StateBuilder`.
2. `SemanticProjector` строит entities/actions; `state_id` — версия состояния.
3. `browse_snapshot` рендерит проекцию (bounded, с `[ref=eN]`), где `ref` —
   opaque handle на entity/action и живёт до следующего snapshot/действия.
4. `browse_click/fill/select` вызывают `prepare_action`/`Executor` с material
   validation, dispatch/effect и без blind retry.
5. `tab`/`tabs` — наши `state_tabs`; один page-level debugger-клиент на таб.
6. `state_find/read/observe/wait/eval` остаются доступны как state-first
   поверхность.

`browse-page/src/input.rs` и `human.rs` не дублируем: наш `Executor` вызывает
их через `TabDriver`, а не переизобретает ввод.

## Порядок

1. **Скелет форка.** Vendored workspace: `browse` + path-зависимости на
   `state-core`/`state-engine`/`state-harness`. Собрать, прогнать
   `browse-conformance`.
2. **Snapshot/ref adapter.** Заменить `snapshot.rs`/`state.rs` на проекцию;
   сохранить имена `browse_snapshot`/`browse_click` и форму refs.
3. **Action adapter.** `browse_click/fill/select` → `state_act`; material
   validation и effect. Оставить browse-ошибки для `unsupported`.
4. **Tabs.** `browse_tabs` → `state_tabs`; владение табом, takeover.
5. **Replay/JSONL.** Оставить запись browse на границе; добавить наши intent
   события и `state_id`/`observation_id`.
6. **Гейт.** Перенести `scenarios` (14) и `qa-combined-v1` (12) в форк; сравнить
   с upstream browse.

## Гейты

- `cargo test --workspace` и `browse-conformance` зелёные.
- `scenarios` 14/14: submit, select, checkbox, late content, tabs, stale refs.
- `qa-combined-v1`: state-first рука 12/12; агент использует `state_*`, не
  `browse_*` по умолчанию.
- Один браузер, один владелец; same-tab attach — явный swap.

## Риски

- Upstream drift: держать state-слой отдельным крейтом/патчем, не размазывать
  по `browse-page`.
- Дублирование input/actionability: не переносить наш `Executor` на сырой CDP,
  если browse уже умеет human input.
- Соблазн оставить два runtime: форк обязан быть единственным продуктом на
  стенде; upstream browse — только baseline.

## Что не делаем

- Не тащим `execute` в default-каталог.
- Не добавляем селекторы в state-контракт.
- Не заявляем паритет по upload/dialogs/screenshots до переноса их тестов.
