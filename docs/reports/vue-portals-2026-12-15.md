# Vue 3: options outside the application root (#94, #293)

Public component examples, not evidence about a private deployment. Vue
versions read from the mounted app in Chromium. No framework data used by
the product. Run `python3 benchmarks/runners/vue_portals.py element` or
`prime` after building `state-harness`; for the external control call
`run(case, cli)` in a fresh [stock session](stock-pointer-2026-12-15.md).

## Primary comparison

State `a48595b` / stock Browse 0.3.1 / Browse / State per site. One
pre-navigation pairing failure; resumed on a dedicated relay. No model.
Request a combobox click, then an exact option and reopen. The independent
observer records the original field, a matching listbox ID from
`aria-controls`, option copies, layout, selection and list object lifetime.
Layout alone cannot certify pointer reachability.

- [Element Plus](https://element-plus.org/en-US/component/select.html),
  Vue 3.5.25. First basic selector: 27 lists, 119 options, 14 `Option2`
  copies and zero visible copies before opening. The linked list was
  already mounted outside the app. Both engines refused the direct
  combobox click twice. Browse identified the overlying placeholder.
- [PrimeVue](https://primevue.dev/datatable/), Vue 3.5.46. No options
  initially. State opened Rows per page, chose 20 and reopened twice.
  The original field persisted, its first list disconnected, a new list
  outside the app reported the choice selected. Browse exact combobox
  lookup failed twice with default and ARIA snapshot searches.

## Separate Element Plus diagnostics

Enter opened the field, but before #293 comment delimiters leaked into
`[ Option2 ]` and the wrapper name contained `v-if` markers. Removing
only comment values restored exact names. A keyboard diagnostic then
found the option but its captured layout lacked area. Two initial
wrapper probes rejected multiple generic actions in the same entity.
With the explicit visible wrapper name and one fresh observation before
option lookup (`element --wrapper`), both new sessions showed one visible
copy, chose Option2 and confirmed it selected on reopening the **same**
list. No forced input or automatic retargeting. The changed route and
extra observation preclude attributing the whole recovery to name cleanup.

Do not infer ownership by proximity, global text uniqueness or last
position in the body. The operator checked the ID relation independently;
the MCP does not yet expose a scoped popup-to-option action contract.
