# Live action checks and legacy-web QA

Follow-up to [the paired identity baseline](identity-frames-2026-12-15.md),
issues #289, #93, #291 and #94. Chromium 155, independent profiles, no model.

## Controlled retest

Rebuilt `state-harness` and repeated the eight local `identity_frames.py`
cases twice. Trusted click witnesses still identified the original after
move and reorder. No trusted click after clone, rename **or changed fragment**
in either run. The latter previously clicked twice. This tests the raw
destination, not what an arbitrary handler will do.

Both same-origin and direct cross-site children now reported trusted
`input` with the requested text followed by a trusted button click in
both runs. The parent cover yielded neither event in both runs. The
earlier State baseline edited through the cover twice; the new results
match the previously measured stock Browse 0.3.1 frame outcomes. An
initial development run failed on top-level-only device emulation;
another produced unknown fill dispatch with no observed input. Fresh
sessions after routing activation through the page supplied the retest.
The MCP scenarios also check a covered remote child, then its actual
text and click delivery across a tab switch. Nested remote ownership,
arbitrary transforms and guaranteed stability after validation remain
outside the claim.

On Librería Desnivel, two fresh State sessions selected España and
Pirineos by exact label, checking the original dependent select after
the second action. Both reached Pirineos without an operator refresh.
Use `resolve(driver, label, 'combobox', 'select')` without the option
argument, then pass the requested label as the action value. This
changes the operator protocol from requiring a delivered option domain;
it does not establish how many samples were needed. The local MCP
regression separately introduces a missing option after observation
and checks refusal of duplicates and replacement.

## Lib.ru: separate Russian legacy-web inventory

`benchmarks/tasks/qa-legacy-ru-v1.json` starts at the library home page.
The classics index had 264 links, four tables and a preformatted listing.
The author index had 83 links. Catalogs reported KOI8-R. Book responses
also showed Windows-1251; do not assume one charset or a fixed switch.

Ran `benchmarks/runners/legacy_ru.py` (`run(cli)` with the official
[stock setup](stock-pointer-2026-12-15.md), dedicated port 19994) in
State / Browse / Browse / State order. Each arm reached all ten expected
URLs across two journeys through the classics index, author, first book,
author again and second book. Both read a nonempty first chapter heading
twice through the independent DOM probe. State used stored find throughout;
Browse needed ARIA fallback for the author twice. No book body retained.
The live-feedback extractor verified the admission link and final title
on separate visits. Final title alone does not establish intermediate
steps or reading comprehension. No model completion score.
