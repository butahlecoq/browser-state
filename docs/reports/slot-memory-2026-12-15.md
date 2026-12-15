# One retained observation or a smaller response? (#94)

In six of seven blocks, removing repeated keys **inside each reply**
saved more accumulated tool text than copying unchanged fields and list
ends from the last view. The two approaches together saved 17.50–29.29%
across blocks. Neither reduces the number of decisions on a fixed trace.

Run `python3 benchmarks/runners/slot_memory.py ROOT` on the same six private
directories as the [host cost audit](context-cost-2026-12-15.md). Replay
the 58 State streams at `6fab842`, including failures; no QA19 attempt.
For each completed tool output, multiply UTF-8 bytes by **subsequent**
observed steps in its session. The denominator is all such byte-steps
in a block, including unchanged and client-truncated text. Excludes files,
errors, tool definitions and other messages. No raw payloads are exported.

Percent saved vs that denominator, not provider tokens or time:

| Block | Views | Byte-steps | Fields | Runs | Reset 4 | Reset 2 | Tables | Combined | Lossy latest |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Regional goals | 35 | 7604531 | 2.86 | 7.43 | 5.98 | 5.23 | 14.19 | 20.08 | 53.12 |
| LF | 12 | 880403 | 0.00 | 0.02 | 0.02 | 0.02 | 17.49 | 17.50 | 15.18 |
| HF | 18 | 531248 | 12.95 | 15.93 | 15.91 | 12.28 | 13.93 | 26.89 | 69.89 |
| Regional QA | 33 | 5880956 | 8.85 | 11.04 | 10.03 | 5.60 | 14.76 | 22.40 | 47.56 |
| ZH | 11 | 582485 | 11.38 | 11.71 | 11.71 | 4.93 | 19.42 | 25.93 | 34.51 |
| QA v2 | 105 | 4795764 | 13.68 | 16.48 | 14.38 | 8.82 | 17.01 | 29.29 | 54.99 |
| Locale QA | 77 | 11937001 | 9.59 | 9.67 | 8.53 | 5.10 | 15.08 | 22.49 | 35.48 |

* **Fields** copies equal values among the eight reusable keys, charging
  for field names and SHA-256 of the entire canonical base. **Runs** also
  copies disjoint equal ends of lists and supplies the replacement middle.
  Keep the checkpoint if smaller or tied. Require an explicit matching
  input state. Clear on navigation, errors, truncation or a view-producing
  tool without a view. No cross-session cache. Reset 4/2 additionally
  forces a full view at the start of each group of four/two views. Only
  one prior view matters, so that reset affects one packet per group.
* **Tables** recursively encode homogeneous object arrays as keys followed
  by positional rows, only if smaller. Different key sets stay distinct.
  **Combined** chooses the cheaper of table encoding the full response or
  table encoding the runs response. Check canonical JSON reconstruction
  at each encoding stage, including nulls, scalar types and list order.
  Object key order and original whitespace are not preserved.
* **Lossy latest** strips previous views from future prompts only once
  a successor arrives. Retain the two pins, outer receipts and all other
  outputs. A removed view may contain the only witness to an earlier
  fact. This control is not a valid replacement for history.

The codec models trusted local serialization of already logged values.
It never transfers action authority, certifies freshness, or establishes
that a live patch was permissible. A missing or mismatched base requires
the saved checkpoint, never a repeated action. The estimate assumes the
compact representation stays in history. Decoding before every model
request saves **zero** prompt text. A machine round trip does not prove
that a model understands positional data or follows a chain of patches.

Next prefer testing self-contained tables first: compare actual tokenizer
counts and blinded answer/target fidelity, especially when rows are reordered
or fields omitted. Do not change the default MCP from these byte counts.
