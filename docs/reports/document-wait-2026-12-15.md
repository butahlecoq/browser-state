# Document-local text waits (#93)

Follow-up to [the shell/child diagnostic](snapshot-bounds-and-frame-waits-2026-12-15.md).
An agent can use `state_find` to locate a control in the intended
document, then pass its action ID and the same state pin to `state_wait`:

```json
{"state_id":4294967299,"document_of":7,"text":"编辑记录","timeout_ms":2000}
```

The numbers illustrate live handles; do not persist them across states.
After a click take the pin and anchor from the new observation. The anchor
need not be the clicked control. No anchor in the intended document means
this mode is unavailable. The wait does not follow replacement documents.

```sh
cargo test -p state-harness --test scenarios document_wait
cargo build --release --locked -p state-harness --bin state-harness
python3 benchmarks/runners/frame_surface.py --scoped target/release/state-harness
```

On the local separate-URL and srcdoc fixtures the top document missed
the editor and reported absence of a rendered child link. The scoped
wait found the link, timed out on its absence, timed out on the editor
before the click and found it afterwards. Independent DOM evidence
confirmed the selected input and editor. `expect.exists` still matched
the hidden row and was inconclusive for the editor. Each mode answers a
different question.

Chromium scenarios also cover shell and sibling decoys, delayed text
replacing the anchor, stale and missing pins, mixed requests, hidden
owners, a replacement document and an inaccessible cross-site owner.
The latter cannot certify absence. This mechanism measures document
body text, not occlusion, viewport intersection, causation or completion.
These are local operator results, not private site or agent outcomes.
