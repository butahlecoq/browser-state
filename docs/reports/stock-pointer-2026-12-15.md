# Stock Browse vs State: blocked pointer recovery (#94)

Both tools stopped at the same obstruction. **Browse explained that the
open menu dialog covered its own opener.** State returned the backend ID
of a covering node. This revises the interpretation of [#283](active-crash-2026-12-14.md):
repeating the opener failed, but the menu could be closed normally.

## Independent runtime

State `b7a5698`, managed Chromium. External Browse **0.3.1** CLI and
relay from `@opencode/browse-linux-x64@0.3.1`, not `--browse-compat` or
the previous patched relay. The running relay executable and npm binary
both hashed to `7298d7d6f5d4ea7247150f3f9b6289343cb31838ae9d0f53fd7375a1a39039d9`.
Official [extension zip](https://github.com/anomalyco/browse/releases/tag/v0.3.1)
verified against release SHA256SUMS:
`1f95b06e25361cabe4570afdb688a280a222c8bf5a2a2799619ea059aea05f38`.
Separate HOME, port 19996, auto-update off, unmodified unpacked release
paired per profile using the supported
[OPENCODE_BROWSER_EXTENSION_ORIGINS](https://github.com/anomalyco/browse/blob/v0.3.1/rust/crates/browse-relay/src/origins.rs)
setting for that unpacked origin. No changes to the existing relay.
Chromium 155.0.8059.84 headless, fresh profile per cell. All 16 primary
viewports measured 1440 × 900. This is not a test of the latest release.

## Paired observations

Two blocks in the order below, State first for odd rows in block one,
Browse first for even rows, reversed in block two. One launcher error
before the first Browse probe started; retained the preceding State result.
Same operator labels and isolated-world trusted click counters per step.
Use State `find`, or Browse snapshot `find` then `mode=aria` if no
unique exact button ref. Resolve again on return. No force or coordinates.

| Forward → return | State completed | Browse completed |
|---|---:|---:|
| Al Jazeera open → repeat opener | 0/2 | 0/2 |
| Eurostat official-site disclosure → collapse | 2/2 | 2/2 |
| Internet Archive login menu → collapse | 2/2 | 2/2 |
| Excalidraw Rectangle → Selection | 2/2 | 2/2 |

Per arm: 14/16 requests had one trusted click on the original node
for that step and the expected ARIA state change. Both refused returns
produced zero clicks and left the opener expanded. No off-target clicks.
Browse found 11/16 refs in the default rendering and five via ARIA
(all four opener requests and one Eurostat return). The ARIA fallback
is a **probe choice**, not an automatic Browse retry. No agent scores,
business outcomes, speed claims or estimates of failure prevalence.

## Separate recovery diagnostics

After the refusal, require one open dialog with focus inside it and
the connected opener still expanded. Two fresh Browse trials used its
suggested Escape once; both changed open dialogs 1 → 0 and opener
expanded true → false with no click. Two further fresh pairs (State
first, then Browse first) resolved the separately named close button.
Both tools recovered 2/2: same dialog and ARIA changes, one trusted click
outside the opener and none on it. The listener distinguishes opener
from other clicks, not which other node. These do not replace the first
block. No consent edits. Escape was an explicit operator decision, not
a universal way to handle arbitrary dialogs.

## What Browse does differently

At upstream `b064d985178468b75a3a3312504ec0b79ede4f94`,
[helpers.js](https://github.com/anomalyco/browse/blob/v0.3.1/rust/crates/browse-page/js/helpers.js#L456-L491)
uses the first usable clipped rect center by default, Playwright hit
target checks and a special case for an associated label.
[actions.rs](https://github.com/anomalyco/browse/blob/v0.3.1/rust/crates/browse-page/src/actions.rs#L137-L195)
also checks parent frame owners and retries obstruction up to three
checks, 150 ms apart subject to deadline. Its refusal included the
covering descendant, enclosing modal dialog, accessible label and point.
There was no evidence that more points would help (see [grid](hit-grid-2026-12-14.md)).
The useful candidate for State is bounded semantic blocker context
and a current read address when identity is proven, not raw HTML,
forced input or automatic dismissal. No runtime change here.

## Reproduce one cell

Run each command with a fresh dedicated profile; dispose of the Browse
profile after each cell. Keep stdout private (errors may contain DOM).
Use `MEDIA2`, `DATA1`, `LIST3`, `EDIT1`. For separate `MEDIA2` diagnostics
append `--recover close` to either, or `--recover escape` to Browse.

```sh
cargo build --locked -p state-harness
python3 benchmarks/runners/pointer_pair.py MEDIA2
python3 benchmarks/runners/pointer_pair.py MEDIA2 --browse /path/to/stock/browse
```

## Follow-up #287

Two new `MEDIA2 --recover close` pairs, State first then Browse first,
same stock setup, fresh profiles, 1440 × 900. On both State refusals
the new error reported `dispatch=not_sent`, three preparation attempts,
stored observation 2, hit tag DIV and an enclosing dialog with region 0,
`aria_modal=true` and name `قائمة التنقل الأساسية`. The operator used the
returned region to scope `state_find` to the stored dialog and chose
the close action there. Browse used a default snapshot ref. The original
opener remained expanded with no click during all four refusals.
Both arms recovered 2/2 with one click outside the opener, zero open
dialogs, the opener collapsed and its center hitting again.

The local Chromium test `obstruction_links_only_the_stored_hit_to_its_dialog`
also checks that `state_expand` resolves the address. Replacing the cover
with a same-position clone after capture leaves `stored_context` null
and dispatch blocked. The real-site comparison demonstrates usable scope,
not a gain in completion or fewer model decisions. The operator already
knew the close label; no site dictionary or recovery policy entered the tool.
