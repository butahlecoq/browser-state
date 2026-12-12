# browse MCP и browser-state: совместимость

Статус: дизайн + первый срез, 2026-12-12. Цель — один браузер, два MCP-клиента,
никакого «кто первый встал, того и тапки».

## Три режима

1. **Swap.** На одном браузере/профиле работает ровно один сервер. Задача
   формулируется одинаково; инструменты либо browse, либо browser-state.
   Переключение — это осознанная замена, а не одновременная работа.
2. **Coexist.** Оба сервера включены, но владеют **разными табами**. Каждый
   открывает свой таб и не трогает чужой. Общие cookies/profile есть, но
   наблюдение и refs у каждого свои.
3. **Intersect.** Оба набора инструментов видны агенту; общие операции
   (`navigate`, `observe`, `act`) можно направить в любой backend. Требует
   явного распределения табов (broker/lease) и общего контракта имён.

## Жёсткие правила

- Один процесс браузера, один профиль, один CDP endpoint.
- Один page-level debugger-клиент на таб. Chrome не даст двум клиентам
  одновременно владеть одним табом; это не «настройка», это ограничение.
- **Не подключаться к табу, который ты не создал и не взял в lease.** По
  умолчанию browser-state открывает новый таб.
- `BROWSER_STATE_TARGET_URL` — явный lease на существующий таб. Это режим swap,
  а не coexist; использовать осознанно.
- Никакого `Target.setAutoAttach` на чужие табы и никакой паузы чужих
  документов.
- Общий профиль значит общие cookies/localStorage. Сброс состояния — задача
  харнесса, а не «магия» сервера.
- `state_id`/`observation_id`/refs живут в своём табе и документе; переключение
  таба инвалидирует наблюдение.
- Распределение табов — ответственность харнесса/человека, не догадка сервера.

## Что уже сделано

- `BrowserAdapter::open_target`/`close_target`; CDP реализация через
  `Target.createTarget`/`Target.closeTarget`.
- `BrowserSession::page_target` при подключении к чужому браузеру открывает
  собственный таб, а не берёт первый попавшийся page target; запущенный самим
  сервером браузер по-прежнему переиспользует свой первый таб.
- `state_tabs {action: list|open|switch|close}`: список page target'ов с
  текущим, открытие, переключение и закрытие. Переключение сбрасывает
  `state`/`projection`/registry и создаёт новую `CaptureSession`, поэтому
  `action_id` из другого таба отклоняется по `state_id`.
- `browse_*` facade в том же MCP: `browse_status`, `browse_navigate`,
  `browse_snapshot`, `browse_click`, `browse_fill`, `browse_select`,
  `browse_eval`, `browse_tabs`. `ref=eN` живёт до следующего snapshot/действия;
  неизвестный ref — явная ошибка. `selector` в fill не поддерживается: это
  осознанный escape hatch browse, а не контракт состояния.
- `TabView.key` — backend key (CDP target id), одинаковый у разных клиентов;
  это идентичность для lease, а не adapter-local `tab`.
- Тесты `a_shared_browser_gets_a_new_owned_tab`,
  `tabs_open_switch_and_close_keep_refs_scoped`,
  `browse_compat_tools_drive_the_same_engine` и
  `two_clients_share_one_browser_on_owned_tabs` (два клиента, один Chromium,
  разные табы, общий backend key).
- Ручная проверка на общем Chromium: 4 существующих таба (включая extension
  onboarding) сохранены, создан 5-й таб; навигация browser-state не изменила
  чужие URL.
- Plan arm удалён: задача приходит на естественном языке, привилегированного
  машинного плана нет.

## Что осталось

- Интеграционный тест двух серверов на одном браузере с реальным browse
  extension.

## Чего не утверждается

- Одновременный attach к одному табу. Это swap, не coexist.
- Что facade делает browser-state полной заменой browse: tabs/upload/dialogs/
  screenshots остаются отдельными возможностями.
- Что у двух серверов одинаковые промпты, токены и качество. Это измеряется
  agent arm, а не планом.
