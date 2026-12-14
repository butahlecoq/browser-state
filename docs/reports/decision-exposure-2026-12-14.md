# What was available before the next decision?

[#94](https://github.com/butahlecoq/browser-state/issues/94) ·
[#271](https://github.com/butahlecoq/browser-state/issues/271)

**A target, a usable argument and evidence of the outcome are three
different things.** An address-only improvement has little room on HF5:
all nine action items already had a page address, yet the session used 13
calls including three evals. LF5 is the opposite extreme: 15 calls,
no native action items, eight stored lookups and five evals. A missing
piece of information need not be a control at all.

## Frozen audit

Use the [original runs](full-comparison-2026-12-14.md) at `6fab842` and
the [grouped sensitivity block](grouped-controls-2026-12-14.md) at
`90bb240`, state arm only. Keep failures. QA19 was not admitted. No new
oracle, model calls or access to hidden expectations for the audit.
LF/HF split the combined inventory; locale variants and regional QA
are not independent sites. The inventories were previously inspected,
so replication here is descriptive, not a blind holdout.

Run `python3 benchmarks/runners/decision_exposure.py --details ROOT`
on each private run directory with its original event paths. Use
`--prefix LF` and `--prefix HF` separately on the combined directory.
The runner reads terminal tool events and checks the count against the
summary. Counts below describe the host log, not provider requests,
attention, successful dispatch or the minimum work for a human.

| Inventory | Steps | Calls | Lookup-only steps | Eval/image-only steps | Steps with actions | Other tool steps | First lookup steps |
|---|---:|---:|---:|---:|---:|---:|---:|
| Ordinary regional | 93 | 92 | 30 | 20 | 23 | 15 | 11 |
| LF reference | 37 | 35 | 11 | 8 | 2 | 10 | 2 |
| HF interaction | 29 | 24 | 1 | 5 | 12 | 6 | 0 |
| Regional QA | 85 | 94 | 19 | 20 | 23 | 18 | 7 |
| ZH | 28 | 27 | 8 | 3 | 8 | 6 | 4 |
| QA v2 | 200 | 186 | 38 | 19 | 75 | 45 | 7 |
| Locale QA | 184 | 189 | 20 | 64 | 56 | 33 | 4 |
| Ordinary grouped | 88 | 89 | 20 | 28 | 20 | 15 | 6 |

Tool steps group calls by assistant message. Other includes navigation,
plans, waits, observations and mixed non-action steps. Steps without
tools, including final answers, appear only in the Steps column.
Lookup means find, expand, entities or read. First lookup steps are the
subset first returning an address later requested and not otherwise
exposed by a page before that request. They measure a possible lever,
not avoidable decisions. A read can also disambiguate, verify or answer.
No exact repeated *explicitly pinned*, non-predicate lookup with identical
arguments and result was detected. This excludes unpinned or rephrased calls.

| Inventory | Requested items | Page | Lookup only | Unclassified | Explicit select | Bound choice | Owner only | Ack / inconclusive |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Ordinary regional | 28 | 12 | 12 | 4 | 5 | 1 | 2 | 27 / 13 |
| LF reference | 2 | 0 | 2 | 0 | 0 | 0 | 0 | 2 / 2 |
| HF interaction | 13 | 13 | 0 | 0 | 1 | 0 | 0 | 13 / 8 |
| Regional QA | 26 | 14 | 8 | 4 | 5 | 1 | 1 | 24 / 11 |
| ZH | 8 | 3 | 4 | 1 | 4 | 1 | 1 | 8 / 2 |
| QA v2 | 85 | 77 | 8 | 0 | 5 | 1 | 0 | 82 / 53 |
| Locale QA | 56 | 50 | 5 | 1 | 12 | 0 | 0 | 53 / 20 |
| Ordinary grouped | 26 | 17 | 6 | 3 | 5 | 1 | 2 | 24 / 10 |

Count requested `act`, `interact` and individual batch items, including
errors. Require a completed response ending strictly before the request
message began, same session and `(state_id, action_id)`, explicit projected
kind in structured actions, compact lines, controls or groups. A page
(including `next`) takes precedence over lookups. Exclude same-message
peers, numeric entity lists, recovery errors and unparseable host truncation
(two locale reads). An old pin may itself be rejected. Unclassified does
not mean invisible. Press/type/hover can use a projected target without
being its default operation. Ack and inconclusive count reported item
outcomes, not task results or missing proof of every possible effect.

Bound choice means an exact requested string in that target's typed
`choices`. Owner only means a matching option on a lookup row containing
that select, not proof it belongs to that child. No credit for label
substrings, inferred defaults, user instructions or arbitrary JS.
This tests one delivery channel; it cannot establish that the agent
needed another lookup. In particular all 12 locale selects come from
six variants of just one site.

## Search across evidence types

Zero-match lookups occurred in every inventory except HF. LF5 had five
across two tool steps. In ZH3, QA10 and QA24, five queries matched text
already delivered in `content_changes` for the same subsequent page
state and observation but returned zero primary matches. This excludes
strings echoed in a plan, query or wait condition. The mismatch is one
of scope: rendered paragraphs need not be entities or actions.

On fresh Chromium captures the new positive-only `rendered_text` section
supplied all five historical LF5 probes (two expand, three entities) on
the Rust 1.85 Vec page. Primary counts stayed zero. Short preceding
headings exposed `push`, `pop` and `len`. Inspecting the first version
revealed omitted inline `None` in the description of `pop`; grouping
inline descendants of paragraphs fixed that loss. Multiple matches are
retained, not resolved to a single answer.

Independent operator probes found excerpts for `binary file` on Python
3.13 tomllib and `too many requests in a given amount of time` on MDN
429 via both reads. MDN `rate limiting` already matched normally and
gave no extra section. The Spanish MDN path returned a not-found page.
On Japanese Python, `バイナリファイル` and `TOML ドキュメント` missed;
using observed wording `無効なTOMLドキュメント` returned two excerpts
via expand and two ordinary entities via entities. French MDN returned
two excerpts for `trop de requêtes` via both reads. These are exploratory
reach checks, not translations scored as new tasks.

The [Lean model](../../specs/paired/Excerpt.lean) checks that clipping
retains the match and respects the budget given a correctly mapped
offset and span. It does not verify Unicode mapping, page completeness
or the Rust implementation. Chromium covers expanding lowercase, partial
windows, inline text, exclusions and unchanged observation IDs. A mock
queue overflow suppresses text on the same otherwise readable fixture.

## Fresh reference block

Clean `914a4b3`, harness SHA-256
`18ab6bfd2ed31af1dbf50cdf4328973f420a343cfd33d655bf95914331b8c423`,
`opencode-go/deepseek-v4.1-flash`. Run `live_feedback.py run
--independent-pairs --suite benchmarks/tasks/live-feedback-combined-v3.json
--tasks LF1 LF2 LF3 LF4 LF5 LF6 --out NEW_DIR`. All sources admitted, one
alternating pair each, no recovery. State passed 6/6 with retained evidence.
Browse passed 5/6: LF1 returned signatures in place of qualified function
names. Retain the strict failure; it is not evidence of failed navigation.

| Metric | State `6fab842` | State `914a4b3` | Browse, fresh block |
|---|---:|---:|---:|
| Steps | 37 | 35 | 31 |
| Calls | 35 | 32 | 25 |
| Eval | 6 | 6 | 9 |
| Tool errors | 1 | 1 | 0 |
| Recorded tokens | 123717 | 126771 | 173637 |
| Wall seconds | 164.036 | 179.362 | 135.642 |

State stored lookups stayed at 15, lookup-only steps rose 11 → 12.
Only one response contained `rendered_text`: LF2, `state_entities` for
“Too Many Requests” on the status index. A later combined region/query
request failed the existing exclusive-filter contract. LF2 took eight
calls versus five previously. LF5 switched strategy: two navigations,
three finds for method links, one multi-entity read and six evals, no
eligible empty search. Its calls fell 15 → 12, wall rose 55.401 → 62.056 s.
The operator result did not carry over to agent adoption.

No causal gain: different trajectories, other intervening engine changes,
variable live latency and concurrent local verification. The next question
is whether the **destination** of a uniquely resolved same-document link
can supply the missing description at read time. A link label alone cannot
prove that relation. Measure reach before adding context globally.
