# Handoff: замена browse на browser-state

Для независимых тестов на `c03a196` используй [протокол A/B и шаблон отчёта](handoff-stand-ab.ru.md).

Статус: интеграционный документ, 2026-12-11. Релиз `v0.1.0`.
Репозиторий: <https://github.com/butahlecoq/browser-state>

Документ описывает, как поставить browser-state, подключить его как MCP-сервер
вместо browse и какие ограничения учитывать. Он не заменяет спеку
[`spec-v0.1.ru.md`](spec-v0.1.ru.md) и архитектуру
[`architecture.md`](architecture.md).

## 1. Что именно вы интегрируете

`browser-state` — это MCP-сервер (`state-harness`), который:

- запускает или подключает Chromium по CDP;
- снимает страницу в каноническое состояние: регионы, сущности, факты,
  действия, покрытие, свежесть;
- отдаёт агенту семантические чтения (`state_find`, `state_entities`,
  `state_read`, `state_expand`, `state_observe`);
- выполняет действия по opaque `action_id` с проверкой материального контекста
  (`state_act`, `state_act_batch`);
- сохраняет разделение `dispatch` и `effect`, не выдаёт `unknown` за успех и не
  делает blind retry после потерянного ответа.

Это **не** Playwright-обёртка и **не** расширение браузера. Один адаптер, один
page target за раз, без селекторов в API.

## 2. Требования

- Rust stable 1.85+ (для сборки из исходников).
- Chrome или Chromium.
- Windows, macOS или Linux.

Важно: релизный архив `v0.1.0` собран под **Linux x86_64**. На Windows
бинарник нужно собрать из исходников (раздел 3). Это не «ругательство на
склонированный репозиторий», а просто отсутствие Windows-артефакта в релизе.

## 3. Сборка на Windows

В PowerShell, из корня клона:

```powershell
rustc --version          # 1.85+
cargo build --release -p state-harness
```

Бинарник:

```text
D:\path\to\browser-state\target\release\state-harness.exe
```

Проверка, что MCP-сервер стартует (он ждёт JSON-RPC на stdin; Ctrl+C для
выхода):

```powershell
.\target\release\state-harness.exe --fact-set decision
```

`--fact-set decision` уменьшает наблюдение: остаются факты, нужные для решения
(`label`, `text`, `value`, `checked`, `selected`, `expanded`, `context`,
`definition`, `signature`, `disabled`, `options` и т.д.), а
`ax`/`attached`/`detached`/`viewport` считаются provenance. Если нужен полный
набор — уберите флаг.

## 4. Два режима браузера

### A. Managed Chromium (рекомендуется для замены browse)

browser-state сам запускает отдельный Chromium. Это лучший вариант: нет
конфликта с расширением browse и его `chrome.debugger`.

Переменные окружения:

```powershell
$env:BROWSER_STATE_CHROMIUM = "C:\Program Files\Google\Chrome\Application\chrome.exe"
$env:BROWSER_STATE_HEADED = "1"                 # видимое окно, удобно для отладки
$env:BROWSER_STATE_DISABLE_EXTENSIONS = "1"     # не тащить расширение browse
# $env:BROWSER_STATE_PROFILE = "D:\bs-profile"  # постоянный профиль, если нужен
```

Без `BROWSER_STATE_PROFILE` используется временный профиль; cookies и логин не
переживают перезапуск. Для повторяемых QA-прогонов лучше задать постоянный
профиль и чистить его между сьютами.

### B. Attach к уже запущенному Chrome

Запустите **отдельный** Chrome с отдельным профилем и портом:

```powershell
& "C:\Program Files\Google\Chrome\Application\chrome.exe" `
  --remote-debugging-port=9222 `
  --user-data-dir="D:\bs-profile" `
  --no-first-run
```

Получите WebSocket URL:

```powershell
(Invoke-RestMethod http://127.0.0.1:9222/json/version).webSocketDebuggerUrl
```

И передайте его:

```powershell
$env:BROWSER_STATE_CDP_URL = "ws://127.0.0.1:9222/devtools/browser/..."
# если на странице несколько табов и нужен конкретный:
$env:BROWSER_STATE_TARGET_URL = "example.com"
```

`BROWSER_STATE_CDP_URL` — именно `ws://`, не `http://`. URL берётся из
`/json/version`.

### Почему нельзя просто подцепиться к табу browse

`browse` использует `chrome.debugger` и держит debugger на рабочем табе. Второй
page-level attach к тому же табу получает `already attached`. Это не баг
browser-state; это ограничение CDP.

Правильные варианты:

1. **Заменить** browse на browser-state: убрать/выключить browse MCP-сервер,
   дать browser-state свой Chromium (режим A).
2. **Держать оба**, но на разных профилях/инстансах Chrome и разных портах.
   Никогда не подключать browser-state к табу, который держит browse.
3. Если нужен именно существующий Chrome — запустить его с чистым профилем без
   расширения browse и с `--remote-debugging-port`.

## 5. Подключение как MCP-сервер

Сервер общается по MCP stdio (JSON-RPC построчно). Имя сервера в конфиге
выбирайте `browser_state`; хост обычно добавляет префикс к инструментам
(`browser_state_state_navigate`).

### opencode

```json
{
  "mcp": {
    "servers": {
      "browser_state": {
        "type": "local",
        "command": [
          "D:/path/to/browser-state/target/release/state-harness.exe",
          "--fact-set",
          "decision"
        ],
        "cwd": "D:/path/to/browser-state",
        "codemode": false,
        "timeout": {
          "startup": 60000,
          "catalog": 60000,
          "execution": 180000
        }
      }
    }
  }
}
```

### Claude Desktop / общий `mcpServers`

```json
{
  "mcpServers": {
    "browser_state": {
      "command": "D:\\path\\to\\browser-state\\target\\release\\state-harness.exe",
      "args": ["--fact-set", "decision"],
      "env": {
        "BROWSER_STATE_CHROMIUM": "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe",
        "BROWSER_STATE_HEADED": "1",
        "BROWSER_STATE_DISABLE_EXTENSIONS": "1"
      }
    }
  }
}
```

В JSON Windows-пути: либо `D:/path/...`, либо `D:\\path\\...`. Одинарные
обратные слэши в JSON — ошибка.

Если хост не даёт задать `cwd`, это не обязательно: бинарник работает из любого
каталога, если `BROWSER_STATE_CHROMIUM` задан абсолютным путём.

### Что убрать

- Выключите MCP-сервер `browse` в конфиге агента, если browser-state заменяет
  его.
- Не оставляйте оба сервера включёнными на одном профиле/табе.
- Расширение browse можно оставить в браузере, но не запускайте его на том же
  профиле, который использует browser-state.

## 6. Сопоставление инструментов browse → browser-state

| browse | browser-state | Комментарий |
|---|---|---|
| `browse_navigate` | `state_navigate` | Возвращает состояние; `compact=true` — сжатый вид |
| `browse_snapshot` | `state_snapshot` / `state_observe` | `state_observe` — компактный вид и delta |
| `browse_click` | `state_act` с `action_id` | `action_id` берётся из состояния |
| `browse_fill` | `state_act` (`fill`) или `state_act_batch` | Несколько полей — одним batch |
| `browse_select` | `state_act` (`select`) | Принимает value или видимый label |
| `browse_eval` | `state_eval` | По умолчанию isolated; `world=main` — явный opt-in |
| `browse_screenshot` | — | Не поддерживается |
| Новые табы/окна | — | Один page target; multi-tab/window пока нет |
| hover / drag / upload | — | Пока нет |
| `browse_snapshot find=...` | `state_find` | Поиск по роли/имени/региону/действию |

Ключевое отличие: в browse вы кликаете по `ref`, в browser-state — по
`action_id`, который вернуло состояние. Перед действием полезно вызвать
`state_find`, чтобы получить кандидатов и их `action_id`.

## 7. Рекомендуемый цикл агента

1. `state_navigate { url, compact: true }` — открыть страницу и получить
   сжатый вид.
2. `state_find { role, name, region?, action? }` — найти цель; если кандидатов
   несколько, сузить `region`/`action`, не угадывать.
3. `state_act { state_id, action_id, value? }` — выполнить действие.
4. `state_observe` / `state_read` — прочитать результат; `delta` доступен, если
   передан `base_observation_id`.
5. `state_act_batch` — заполнить несколько полей одним вызовом.
6. `state_wait` — дождаться текста/URL/сеттла после асинхронного действия.
7. `state_tabs {action: list|open|switch|close}` — список, открытие,
   переключение и закрытие табов. Сессия владеет табом, который открыла;
   переключение инвалидирует старые `action_id`.
8. `state_plan` — чеклист для длинного сценария.

QA-задача приходит как цель и шаги на естественном языке; привилегированного
машинного плана нет. Агент проходит шаги через те же примитивы: `state_find` →
`state_act` → `state_observe`/`state_wait`, а `state_plan` остаётся его
собственным чеклистом, а не форматом бенчмарка.

## 8. Семантика, которую нельзя игнорировать

- `state_id` — версия знаний движка; `observation_id` — то, что реально
  доставлено агенту. Это разные вещи.
- Действие валидируется против `state_id`; устаревший `action_id` отклоняется.
- `unknown` не равно `false`, `0`, пустоте или «свежо». Если факт не наблюдён,
  он остаётся unknown или попадает в omission ledger с причиной.
- `dispatch` и `effect` — независимые оси. Потерянный ответ после отправки —
  `unknown`; повторять side effect вслепую нельзя.
- Чтения (`state_find`, `state_entities`, `state_read`, `state_expand`) не
  трогают браузер. Новые факты требует `state_observe`/`state_navigate`.
- `state_eval` — fallback, не основной способ чтения. По умолчанию isolated
  world; `world=main` — только если действительно нужен доступ к page JS.

## 9. Smoke test после подключения

1. В агенте вызовите `tools/list`: должны быть `state_navigate`,
   `state_snapshot`, `state_find`, `state_entities`, `state_read`, `state_act`,
   `state_act_batch`, `state_wait`, `state_eval`, `state_observe`,
   `state_expand`, `state_scroll`, `state_plan`.
2. `state_navigate { "url": "https://example.com", "compact": true }`.
3. `state_find { "role": "link", "name": "More information" }`.
4. `state_act` по полученному `action_id`.
5. `state_observe { "compact": true }` — убедиться, что состояние обновилось.

Локальная проверка real-browser контрактов:

```powershell
$env:BROWSER_STATE_CHROMIUM = "C:\Program Files\Google\Chrome\Application\chrome.exe"
cargo test -p state-harness --test scenarios
```

## 10. Troubleshooting

| Симптом | Причина | Что делать |
|---|---|---|
| `could not spawn ...` | Не найден Chrome/Chromium | Задать `BROWSER_STATE_CHROMIUM` абсолютным путём |
| `already attached` | Таб уже держит browse/другой CDP-клиент | Свой Chromium/профиль; выключить browse; не делить таб |
| `no page target` | Нет подходящего page target | `BROWSER_STATE_TARGET_URL` или managed launch |
| `failed to connect` | В `BROWSER_STATE_CDP_URL` передан `http://` | Взять `webSocketDebuggerUrl` (`ws://`) из `/json/version` |
| MCP-сервер не стартует | Хост не нашёл `cargo`/бинарь | Указать абсолютный путь к `.exe`, не `cargo run` |
| «ругается на клонированный репозиторий» | Хост ждёт бинарь/каталог, а не git-состояние | `cwd` не обязателен; команда — абсолютный `.exe` |
| Релизный `.tar.gz` не запускается на Windows | Артефакт Linux x86_64 | Собрать из исходников (раздел 3) |
| Страница пустая/`about:blank` | Браузер запущен без URL | `state_navigate` после старта |
| Действие отклонено | Устаревший `state_id`/`action_id` | Перечитать состояние и взять новый `action_id` |

Логи сервера идут в stderr; MCP-хост обычно показывает их в своём логе.

## 11. Честные ограничения относительно browse

browser-state сильнее в покрытии/неизвестности, материальной валидации,
batch-действиях и проверяемом эффекте. Но сейчас у него **нет**:

- multi-tab и multi-window сценариев;
- hover, drag-and-drop, file upload;
- скриншотов и визуального grounding;
- OOPIF/iframe-покрытия в том же объёме, что у расширения;
- эмуляции viewport/сети (её сознательно не делаем).

Если ваш кейс зависит от этих возможностей, browse пока остаётся нужен. Для
форм, логинов, select, динамической загрузки, таблиц и чтения документации
browser-state уже покрывает сценарий.

## 12. Что считать успешной заменой

- Агент проходит 3–5 ваших реальных кейсов без browse.
- Нет `already attached` и гонок за один профиль.
- На повторном прогоне состояние не «стареет»: после действия агент видит
  `unknown`/`dirty`, а не ложный успех.
- Суммарная стоимость (время + токены) не выше browse на вашем наборе.

Если что-то падает — пришлите stderr сервера, конфиг MCP (без секретов), URL и
последовательность вызовов. Этого достаточно, чтобы воспроизвести.
