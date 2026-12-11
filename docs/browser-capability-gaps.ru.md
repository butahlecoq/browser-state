# Browser capability gaps

Статус: карта пробелов, 2026-12-11. Не обещание паритета, а список того, чего
у browser-state нет по сравнению с полноценным браузерным агентом.

Главное: **state-first ядро уже сильное в наблюдении и проверке эффекта, но
поверхность действий и окружения узкая.** Это не одна фича, а несколько
независимых слоёв.

## Матрица

| Возможность | Сейчас | Влияние на QA | Приоритет |
|---|---|---|---|
| Список табов / открыть / переключить / закрыть | нет | OAuth, `target=_blank`, очереди, сравнение двух страниц | **P0** |
| Новые окна и popup | нет | платежи, внешние формы, подтверждения | **P0** |
| File upload | нет | формы с документами, аватары, импорт | **P0** |
| Alerts / confirm / prompt | нет | подтверждения удаления, нативные диалоги | **P0** |
| Session snapshot / restore (cookies, localStorage) | только профиль браузера | повторяемые QA-прогоны, изоляция кейсов | **P0** |
| Hover | нет | меню, tooltip, custom widgets | P1 |
| Drag and drop | нет | сортировка, kanban, загрузка файлов | P1 |
| Modifier keys (Ctrl/Shift/Alt/Meta) | нет | горячие клавиши, выделение, копирование | P1 |
| Back / forward history | нет | многошаговые сценарии, возврат после ошибки | P2 |
| Screenshots / visual evidence | нет | canvas, кастомные виджеты, отчётность | P2 |
| Viewport / device emulation | фиксировано 1440×900 | мобильные layout, responsive QA | P2 |
| Network emulation / mocking | нет | медленная сеть, 500-е, офлайн | P3 |
| Permissions / geolocation / clipboard | нет | карты, уведомления, вставка | P3 |
| Downloads | блокируются/нет | экспорт, отчёты | P3 |
| Iframes | частично: frames снимаются | OOPIF и кросс-доменные фреймы не покрыты полностью | P1 |
| Shadow DOM | не проверено | Web Components | P1 |
| Canvas / WebGL | нет | визуальные приложения, графики | P3 |
| Несколько профилей/контекстов | нет | параллельные сессии | P3 |

## Что уже есть и не требует «паритета»

- каноническое состояние с coverage/freshness/unknown и omission ledger;
- материальная валидация действий и разделение dispatch/effect;
- `state_find` по роли/имени/региону/действию;
- batch-действия и batch-чтение;
- delta и компактный effect-detail;
- детерминированная проекция, section/definition context, live AX state;
- план-раннер в harness (не MCP) с семантическими целями.

## Контракты для P0

### Табы и окна

- `state_tabs` — список page targets с id, url, title, active.
- `state_tab_open {url}` / `state_tab_switch {tab}` / `state_tab_close {tab}`.
- Ссылки остаются target-scoped: `NodeRef` уже содержит target/frame/epoch.
- `state_id` покрывает выбранный target; остальные табы — явно `unobserved`,
  не «свежие».
- Переключение таба инвалидирует активное наблюдение; действие со stale ref
  отклоняется.
- Новый таб без capture — `unknown`, не пустая страница.

### Upload

- Операция `upload` у `state_act` с путём к локальному файлу.
- Валидируется, что target — file input; путь не приходит со страницы.
- Dispatch/effect: факт `files` меняется, иначе `inconclusive`/`assert fail`
  в информационном отчёте.
- Никаких произвольных путей из web-контента.

### Alerts / confirm / prompt

- Событие диалога приходит от адаптера; состояние явно говорит `dialog_open`.
- `state_dialog {accept|dismiss, text?}`; иначе действие на странице не идёт.
- Таймаут/потеря диалога — `unknown`, без blind retry.

### Session snapshot

- `state_session_save` / `state_session_restore` для cookies + localStorage +
  sessionStorage выбранного origin.
- Восстановление не делает coverage «свежим»; после restore нужен capture.
- Снимок версионируется по origin и времени; секреты не попадают в лог.

## Контракты для P1

- Hover: операция без эффекта; проверяется material context, не «клик».
- Drag: source ref + target ref/координаты; две точки, один dispatch.
- Modifiers: `press` с явным списком модификаторов; без chord-магии.
- Iframes/OOPIF: attach к frame target, отдельная coverage-запись; нет
  «тихого» пропуска.
- Shadow DOM: узлы внутри shadow root либо покрыты, либо явно исключены.

## Как выбирать, что делать

1. Взять реальный QA-кейс, который сейчас нельзя пройти.
2. Если без фичи кейс не проходит — это P0/P1, а не «для паритета».
3. Сформулировать state-контракт: coverage, freshness, refs, unknown,
   dispatch/effect.
4. Добавить негативный тест: нет диалога, нет файла, закрытый таб, stale ref.
5. Мерить completion и стоимость до/после; не добавлять фичу только потому,
   что она есть в browse.

## Граница

- MCP остаётся примитивами; сценарии и планы — в harness/eval.
- В `crates/` нет сайтовых селекторов, маршрутов и task-веток.
- Визуальные и сетевые фичи не должны превращать `unknown` в «всё хорошо».
- Паритет с browse не заявляется, пока P0/P1 не покрыты и не измерены.
