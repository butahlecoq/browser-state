# Browse-compatible MCP facade

Статус: дизайн, 2026-12-11. Вопрос: можно ли browser-state использовать как
полную замену browse с теми же ручками и интерфейсом?

Короткий ответ: **не сегодня**. Можно сделать интерфейсно-совместимый шим для
подмножества; полная замена требует закрыть карту возможностей
([`browser-capability-gaps.ru.md`](browser-capability-gaps.ru.md)).

## Три разных «совместимости»

1. **Interface-compatible** — те же имена инструментов и аргументы
   (`browse_navigate`, `browse_snapshot`, `browse_click`, …). Достижимо шимом.
2. **Behavior-compatible** — те же возможности: табы, окна, upload, dialogs,
   hover, drag, screenshots, viewport. Требует P0/P1 фич.
3. **Drop-in** — клиент/промпт не меняются и качество не падает. Требует 1+2 и
   проверки на реальных кейсах.

Сейчас у нас сильный state-first API и узкая поверхность. Полный drop-in
заявлять нельзя.

## Сопоставление ручек

| browse | state-примитив | Комментарий |
|---|---|---|
| `browse_navigate {url, tab?, waitUntil?}` | `state_navigate {url}` | `tab` пока не поддерживается |
| `browse_snapshot {tab?, find?, context?}` | `state_snapshot` + рендер дерева | нужен browse-подобный вид и eN-refs |
| `browse_click {tab?, ref}` | `state_act {action_id}` | ref → action id через таблицу |
| `browse_fill {tab?, fields:[{ref,value}]}` | `state_act_batch` | несколько полей одним вызовом |
| `browse_select {tab?, ref, values, by}` | `state_act {action_id, value}` | value или label |
| `browse_eval {tab?, expression}` | `state_eval {world:"main"}` | browse eval идёт в page context |
| `browse_screenshot {tab?, format}` | нет | можно добавить CDP screenshot |
| новые табы/окна | нет | P0 |
| upload / dialogs / hover / drag | нет | P0/P1 |

## Шим: `browse_compat`

Отдельный MCP-сервер в harness, не в core:

- держит `BrowserSession` и таблицу `ref -> {entity, action_id}` на один
  snapshot;
- `browse_snapshot` рендерит browse-подобное дерево из проекции: role, name,
  value/checked, `[ref=eN]`; `find/context` фильтруют вид;
- `browse_click/fill/select` валидируют ref и вызывают обычный
  `state_act`/`state_act_batch`; stale ref → явная ошибка;
- `browse_eval` вызывает `state_eval` в `world=main` (как page context);
- `browse_screenshot` — либо CDP screenshot, либо явный `unsupported`;
- `tab`-аргументы и неподдержанные операции возвращают `unsupported` с
  причиной, а не молча делают другое.

Важно: шим — это фасад для миграции. Основной API остаётся state-first;
шим не должен протаскивать селекторы или скрывать unknown.

## Контракт ref

- `ref` живёт только до следующего snapshot/observation.
- `ref` мапится на `action_id` и `entity`; действие валидируется против
  `state_id`, как обычный `state_act`.
- Переключение таба/навигация инвалидирует таблицу refs.
- Неизвестный/устаревший ref — ошибка, не «первый похожий».

## Что поддерживается в первом шиме

- navigate, snapshot, click, fill, select, eval для одной страницы.
- Никаких табов, upload, dialogs, hover, drag, screenshots (пока).
- Явный список `unsupported` в описании сервера.

## Гейт

- Ваш browse-промпт/агент проходит те же 3–5 кейсов через шим без изменения
  вызовов, кроме неподдержанных операций.
- Completion не ниже browse на поддерживаемом подмножестве.
- Неподдержанная операция даёт понятную ошибку, а не тихую подмену.
- State-native API не регрессирует.

## Порядок

1. Шим для поддерживаемого подмножества + тесты ref/stale.
2. P0: табы/окна, upload, dialogs, session snapshots.
3. P1: hover/drag/modifiers, OOPIF/shadow DOM.
4. Только после этого — разговор о полном drop-in.

## Не-цели

- Не выдавать шим за полный browse, пока P0/P1 не покрыты.
- Не добавлять сайтовые селекторы/маршруты.
- Не смешивать browse- и state-семантику в одном ответе без явного статуса.
