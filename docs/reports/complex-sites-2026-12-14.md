# Complex production sites: first panel (#281)

[Inventory with URLs, risks and candidate journeys](../../benchmarks/runtime/complex-v1.json).
These 24 additional hosts are separate from the [original eleven](runtime-map-2026-12-14.md).
The strongest repeat cases were Rakuten (node disconnected), Al Jazeera
(center no longer hits the node) and Naver News (no usable in-view center).
They exercise different failure modes without an operator clicking anything.

## First block

Chromium 155.0.8059.84, `0219188`, harness SHA-256
`a7ba56bf7864a0251fbcaeaabd55711d6a4e8de475c351c54de54fa00e36a8c9`,
inventory SHA-256 `724e1dc1fa503dbf2665b0da4c882282904f8aa23cac8e819648cb83f14f84e6`.
`python3 benchmarks/runners/runtime_map.py --complex`. One managed session
per site, initial navigation and five immediate refreshes. All 24 returned
observations; this is **not** 24 successful page admissions or QA verdicts.

`Actions` = projected total, first → last. `Tracked` = original main-document
cohort (up to 512 links, buttons, inputs, textareas, selects and ARIA buttons).
`Late` = signature matched the initial sample at sample two but differed
later. `Lost` = initially hit by center, later missed at least once.
`ms` = median host refresh duration, excluding isolated JS measurement.
The cohorts are not a join to MCP actions. Empty cohorts cannot establish
stability. URL matching ignores fragments, not queries.

| ID | Service | Actions | Tracked | Late | Lost | ms | First-block observation |
|---|---|---:|---:|---:|---:|---:|---|
| GEO1 | OpenStreetMap | 60 | 90 | 0 | 0 | 150 | Duplicate AX IDs |
| GEO2 | Windy | 5 → 36 | 4 | 0 | 0 | 341 | Two canvases; URL diverged after first capture |
| GEO3 | USGS | 131 | 83 | 1 | 1 | 284 | 23 canvases; URL differed throughout |
| TRIP1 | SBB | 0 | 0 | — | — | 10 | Untitled; unavailable for interaction assessment |
| TRIP2 | TfL | 128 | 512 | 0 | 0 | 4661 | Up to seven direct frames; unsupported frame |
| TRIP3 | China Railway 12306 | 94 | 208 | 0 | 0 | 284 | `interactive` throughout; 47/47 initial centers missed |
| SHOP1 | IKEA France | 375 → 392 | 384 | 0 | 0 | 1696 | Open shadow host |
| SHOP2 | Mercado Libre Argentina | 2 | 3 | 0 | 0 | 16 | Untitled sparse response; admission unresolved |
| SHOP3 | Rakuten | 523 → 689 | 512 | 0 | 2 | 4870 | 471 signatures changed; two disconnections |
| DATA1 | Eurostat | 7 → 79 | 9 | 0 | 0 | 184 | 7, 7, 79 despite complete ready state |
| DATA2 | Our World in Data | 1393 | 417 | 0 | 0 | 1335 | 24/52 initial centers missed |
| DATA3 | Bank of Russia | 51 | 100 | 3 | 0 | 260 | Late changes despite unchanged count |
| EDIT1 | Excalidraw | 44 | 28 | 0 | 0 | 101 | Two canvases |
| EDIT2 | Desmos | 33 | 92 | 0 | 0 | 161 | One canvas; one signature changed |
| EDIT3 | diagrams.net | 0 | 0 | — | — | 17 | Title present; no projected actions during the window |
| MEDIA1 | ARTE | 168 → 180 | 257 | 177 | 0 | 445 | Late changes after equal pair |
| MEDIA2 | Al Jazeera | 477 → 506 | 352 | 6 | 6 | 1495 | RTL document, six late changes |
| MEDIA3 | Naver News | 1296 → 1300 | 512 | 10 | 1 | 1665 | Up to seven direct frames |
| FORM1 | Wise | 372 | 185 | 0 | 0 | 593 | 19/22 initial centers missed |
| FORM2 | Japan Post | 77 | 498 | 0 | 0 | 213 | URL differed throughout |
| FORM3 | Correios | 82 | 64 | 0 | 0 | 137 | Duplicate AX IDs |
| LIST1 | GitHub Issues | 621 → 660 | 382 | 0 | 0 | 952 | 29 open shadow hosts |
| LIST2 | PubMed | 3 | 2 | — | — | 24 | reCAPTCHA, not the requested results; no retry |
| LIST3 | Internet Archive | 22 | 0 | — | — | 87 | One open shadow host; light-DOM cohort empty |

## Independent follow-ups

Two fresh runs of `--complex --only GEO3 SHOP3 MEDIA2 MEDIA3 MEDIA1 TRIP3`,
with one diagnostic block between them. Count each node once by its first
lost hit. A miss at an in-view center is not proof of an overlay or an
impossible click. A missing center means zero area or outside the viewport.
An observed disconnect does not prove a replacement inherited the same role.

| Site | First run / repeat 1 / repeat 2 lost hits | Repeat evidence |
|---|---|---|
| Rakuten | 2 / 1 / 1 | One original node disconnected in each repeat even with 689 actions throughout both repeats |
| Al Jazeera | 6 / 6 / 6 | Both repeats lost six hits with centers still in view |
| Naver News | 1 / 1 / 1 | Both repeats lost the in-view center of one original node |
| USGS | 1 / 0 / 0 | Did not reproduce; requested URL differed in all sessions |
| ARTE | 0 / 0 / 5 | Second repeat lost five in-view hits; late changes 177 / 0 / 177 |
| China Railway | 0 / 0 / 0 | No initially successful centers to lose in first block; both repeats reached 203 actions with 1/43 initial misses |

`--complex --only TRIP1 SHOP2 EDIT3 LIST3 GEO2 FORM2` confirmed sparse or
empty responses on SBB, Mercado Libre and diagrams.net. Internet Archive
grew from 22 to 26 projected actions with no tracked light-DOM controls.
Windy and Japan Post again changed URL, ending on the requested host.
Preserve all of these as diagnostics, not substitutes for successful journeys.

The passive probe cannot establish input delivery, business correctness,
continuous stability or whether any specific click would fail. Next priority:
compare actual preparation and pre-dispatch refusal on reversible interactions,
with independent target identity checks and no submit, payment or publication.
