# Where the context grows (#94)

In the [frozen comparison](full-comparison-2026-12-14.md) State started
with less recorded input but returned more tool text in every block.
The largest source in six of seven blocks was `state_act`, mostly its
next observation. Switching to `compact` by default is not supported by
the current same-observation probes.

## Host events at 6fab842

Run `python3 benchmarks/runners/context_cost.py --tools ROOT/*` with the
six private inventory directories under ROOT. The runner uses the published
CSV as manifest, skips the two unavailable QA19 cells and checks steps,
calls, errors, token sums and cache reads for all 116 attempts, including
failures. LF and HF remain separate. Each cell below is State / stock Browse.

| Block | Steps | Input | Cache reads | Output text bytes | Full-retention byte-steps |
|---|---:|---:|---:|---:|---:|
| Regional goals | 93 / 112 | 269940 / 200787 | 2696960 / 2225024 | 644826 / 108706 | 7604531 / 2015454 |
| LF | 37 / 33 | 118380 / 169550 | 345088 / 295808 | 200116 / 21403 | 880403 / 48348 |
| HF | 29 / 32 | 76874 / 137017 | 235264 / 308864 | 89337 / 6364 | 531248 / 27230 |
| QA v2 | 200 / 246 | 518935 / 653124 | 1980032 / 3029120 | 902867 / 108748 | 4795764 / 801106 |
| Regional QA | 85 / 91 | 235700 / 183072 | 2196096 / 1563392 | 533658 / 85028 | 5880956 / 1179461 |
| Locale QA | 184 / 233 | 485621 / 406545 | 4576384 / 4064128 | 1032750 / 143308 | 11937001 / 2367827 |
| ZH | 28 / 40 | 69472 / 103890 | 287232 / 614912 | 113466 / 47624 | 582485 / 442134 |

Input and cache reads are separate step-finish counters; cache writes
were zero. The first step's mean input plus cache reads ranged across
blocks from 5026–5186 for State versus 13364–13522 for Browse. This
includes the initial task and cannot isolate tool schemas. Subtracting
each session's first-step count from each of its steps and averaging
the residual over regional goal steps gives 26843 / 8266. This is
growth relative to a flat baseline, not attribution to a tool.

Count the UTF-8 `state.output` string once on completed calls, excluding
file payloads, error messages and metadata copies. Only two host truncation
flags were true, both locale QA, one `expand` and one `entities` (before
the later pagination change). Byte-steps multiply each text size by the
number of subsequent observed steps in that session. This scenario assumes
full retention. Neither provider delivery, request counts, tokenizer costs
nor billing follow from these logs. In particular LF had much more text
but lower recorded input for State.

## What repeats?

Whole identical output strings after their first occurrence accounted for
at most 1456 State bytes in any block. Parts of different replies repeat:

| State block | Completed act | Explicit compact=true | Act bytes | Of which next | Net field overlap |
|---|---:|---:|---:|---:|---:|
| Regional goals | 19 | 11 | 268792 | 259418 | 18429 |
| LF | 2 | 2 | 14857 | 14256 | 0 |
| HF | 11 | 0 | 44536 | 39232 | 18929 |
| QA v2 | 65 | 25 | 487529 | 441981 | 128758 |
| Regional QA | 19 | 5 | 193059 | 184550 | 56765 |
| Locale QA | 53 | 8 | 409728 | 370144 | 207838 |
| ZH | 7 | 0 | 45934 | 39082 | 18265 |

Measure minified UTF-8 JSON. For each `next`, compare the eight currently
reusable keys with the last recognized page view matching the action's
input state. Replace only identical fields, subtract marker overhead and
floor at zero per call. All completed actions had a matching prior state;
none supplied `applied_observation_id`. Overlap is a content diagnostic,
not available savings: the archive cannot establish client retention,
unambiguous delivery or a safe projection patch.

## Same-pin Chromium probes at a4feafb

`cargo build --release --locked -p state-harness`, then
`python3 benchmarks/runners/context_views.py target/release/state-harness`.
Compare the default full result with `state_observe(refresh=false)` at
identical state, observation and URL. Count distinct explicit click, fill
and select (ID, operation) pairs in actions, surface lines, controls,
select domains and groups. Equal counts do not imply equal decision facts.

| Page | Full bytes | Compact bytes | Only full refs | Only compact refs |
|---|---:|---:|---:|---:|
| Selenium form | 5580 | 7632 | 0 | 0 |
| Python | 7408 | 14407 | 9 | 0 |
| Rust | 5721 | 7671 | 20 | 1 |
| flatpickr | 5979 | 13926 | 13 | 18 |
| PrimeVue | 13043 | 13927 | 16 | 2 |
| Local 2 fields | 849 | 2627 | 0 | 0 |
| Local 24 fields | 6299 | 6924 | 3 | 0 |
| Local 80 fields | 11417 | 9652 | 3 | 0 |

Element navigation was unconfirmed and excluded. Public pages use the
navigation result, without a readiness claim. Local fixtures use the
post-fill view. The data URL itself grows with field count. Compact adds
evidence including controls, ledger and omissions; it can also collapse
actions. Neither form consistently contains the other.

On separate fresh local runs retaining the navigation result and sending
its acknowledgement, `actions`, `entities` and `regions` were reused.
Complete act sizes reconstructed from those fields matched the earlier
unconditional sizes: 1420 → 1086, 6870 → 2962 and 11988 → 7912 bytes
for 2, 24 and 80 fields. One 80-field run returned a tool error of
unrecorded cause; three fresh follow-ups agreed on the latter sizes.
These are successful reply sizes, not a reliability or speed estimate.

Next test a retaining consumer against the full checkpoint control.
Require identical reconstructed evidence, including after cache eviction
and ambiguous pins, and measure what actually reaches the model. Expanding
the response back into every prompt may save transport bytes only.
