# Один движок: state-first ядро и browse-совместимая поверхность

Статус: решение и первый срез, 2026-12-12.

## Одно решение, не два клиента

Продукт — **один движок**, который владеет браузером. Внутри него:

- state-first ядро: capture → canonical state → projection → `state_find` /
  `state_read` / `state_act` / `state_wait` / `state_tabs`;
- browse-совместимая поверхность: `browse_snapshot` / `browse_click` /
  `browse_fill` / `browse_select` / `browse_eval` / `browse_tabs` /
  `browse_navigate` / `browse_status`;
- один MCP-процесс, один браузер, один набор табов.

Нет «второго клиента», «второго сервера» и «двух владельцев браузера». Есть один
движок и два режима его поверхности.

## Режимы поверхности

| Режим | Каталог | Для чего |
|---|---|---|
| `native` (по умолчанию) | `state_*` | Агент ведёт себя как browser-state: семантические цели, opaque ids, coverage/unknown, material validation |
| `--browse-compat` | `state_*` + `browse_*` | Харнесс уже говорит на browse; вызовы `browse_*` мапятся на тот же движок |

`browse_*` не появляются в каталоге по умолчанию. Это осознанное решение:
если агент видит browse-поверхность рядом с state-поверхностью, он дрейфует в
browse-поведение (`ref` → `click` → `snapshot`), а мы хотим state-first
поведение. Compat включается флагом, когда он действительно нужен.

## Что сохраняем из browser-state

- `state_id` ≠ `observation_id`; действие валидируется против `state_id`.
- `state_find` по роли/имени/региону/действию; `state_read` без наблюдения.
- Покрытие/свежесть/`unknown`; `complete_in_scope` не означает полноту.
- Material validation: роль, имя, label, регион, состояние до действия.
- Dispatch и effect — разные оси; потерянный ответ = `unknown`, без повтора.
- Bounded observations и omission ledger; никаких «первый похожий».
- `state_tabs` list/open/switch/close; явный switch активирует вкладку,
  пересоздаёт capture-сессию и отклоняет старые refs по `state_id`.
  Выбор `tab` для чтения через browse не выводит вкладку на передний план.
  Для клика в скрытой вкладке сначала нужно явно переключиться на неё.

## Как это выглядит в browse-парадигме

- `browse_snapshot` — это проекция состояния, а не сырое DOM-дерево:
  `state_id`, `url`, `title`, bounded entities, `[ref=eN]`.
- `ref` — opaque handle на entity/action, а не CSS-селектор; умирает на
  следующем snapshot/действии, неизвестный ref — явная ошибка.
- `browse_click/fill/select` идут через `state_act`/`state_act_batch`, поэтому
  material validation и effect semantics сохраняются.
- `browse_eval` — явный main-world escape hatch, как `state_eval world=main`.
- `browse_tabs` — тот же `state_tabs`, без второго браузера.
- `selector` в fill не поддерживается: это browse-escape, а не контракт
  состояния. Ответ — `unsupported` с подсказкой использовать ref.

## Табы и владение

- Один движок создаёт/арендует таб и работает в нём.
- При подключении к чужому браузеру движок открывает свой таб, а не берёт
  первый page target.
- `BROWSER_STATE_TARGET_URL` — явный takeover существующего таба.
- `TabView.key` (CDP target id) — стабильная идентичность таба внутри движка.
- Один page-level debugger-клиент на таб — ограничение Chrome; его не обходим.

## Fork browse

browse — открытый репозиторий. Долгосрочная упаковка — **форк browse**, в
котором state-ядро является основой, а browse-поверхность — совместимым краем.
Текущий репозиторий содержит это ядро и поверхность; отдельный runtime browse на
стенде не нужен. Форк не делается «вторым сервером»: это одна кодовая база,
один браузер, один каталог инструментов.

## Проверка

Полный `qa-combined-v1`, 12 задач, обе руки, 2026-12-12, state-first default:

- unified MCP: **12/12**, 273.8 s, 143 079 input-токенов, **70 вызовов**;
- browse: **12/12**, 510.0 s, 204 328, 120;
- 24/24 валидных ячеек, ни одна задача не потеряна;
- агент сделал 70 state-вызовов и **ноль** browse-вызовов.

Предыдущий прогон с обоими поверхностями в каталоге дал 77 browse-вызовов из
144 — это и была причина сделать state-first режимом по умолчанию. Отчёты:
`docs/reports/qa-state-first-2026-12-12.md` (актуальный) и
`docs/reports/qa-merge-2026-12-12.md` (исторический).

## Чего не утверждаем

- Одновременный attach к одному табу — это swap, не coexist.
- Stock browse `execute` sandbox не реализован; покрыт гранулярный каталог.
- Один прогон — не статистический рейтинг.
