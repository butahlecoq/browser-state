# Does repeated-action context transfer to public listings? (#94)

**Do not enable it by default.** The [filtered prototype](qa-branches-2026-12-16.md)
helped on two-card fixtures. On ten live listings, none of the first
24 actions carried the requested fact in its added branch text. The
model comparison was interrupted; the coverage result comes from a
separate, complete Chromium check.

## What this tests

The local trial made the relevant information a sibling of a repeated
link. On public pages we asked for an attribute of a named item without
assuming that structure. The goals are read-only, on one page. They do
not measure selection accuracy when a repeated link actually must be
clicked. Sites were not used to develop the branch filter. This is a
purposive selection of accessible listings, not a random sample of the
web. Pages requiring a human check or returning access errors were not
admitted. No bypasses.

We inspected rendered page text to choose the questions. Before running
models, freeze the URL, wording and expected text pattern. In independent
Chromium visits, check the association in normalized `body.innerText`
before and after the series; all ten answers were stable. The patterns
confirm previously observed values, not the truth of the site's claims.
Only the URL, question, output format and instruction to stay on the
page without editing, submitting or changing settings reached the agent.

Private inventory `public94-transfer`, task JSON SHA-256
`01c849e2c78adacf59a320abc6b9c8328455312252c7c1af944b238ab56a3f22`.
Main `72f864b` has the same crates as `db6eb61`. Native baseline binary
SHA-256 `486e2f2956349f56075b30660b2f5a117ad77b2505beca8857ecead2691f1e11`;
unchanged filtered binary from `branch94-guard`
`3d31749e5aaa5a4bb977a713de6d8282cee14c4f58bd620c731268bf69e93a57`.

## Delivery before model behavior

Separate operator visits in fresh Chromium sessions. `Added` counts
actions with `branch_text` among the first 24, not distinct strings.
`All` is the action count on that capture. `Query` asks whether a
single entity's label and delivered facts together contained an anchor
and the expected value in the first `state_entities` response on the
same pin. We chose the queries manually **after** the model runs.
Both builds produced the same yes/no results. These are positive text
checks, not a guarantee of the relationship or a test of agent routing.

| Page | Requested fact | Query anchor | Added | All | Query |
|---|---|---|---:|---:|---|
| [Met](https://www.metmuseum.org/exhibitions) | EN exhibition closing date | Costume Art | 3 | 195 | no |
| [NASA](https://www.nasa.gov/news/all-news/) | ZH article reading time | Aqua Satellite Eyes Punjab Fires | 1 | 191 | yes |
| [Gutenberg](https://www.gutenberg.org/browse/scores/top) | EN yesterday's book count | Moby Dick | 4 | 668 | yes |
| [Nobel Prize](https://www.nobelprize.org/prizes/lists/all-nobel-peace-prizes/) | ZH Peace Prize laureate | 2024 | 0 | 76 | yes |
| [Academy](https://www.oscars.org/oscars/ceremonies/2024) | EN leading actor nominee's film | Jeffrey Wright | 0 | 153 | no |
| [Federal Reserve](https://www.federalreserve.gov/monetarypolicy/fomccalendars.htm) | ZH March 2025 minutes release date | March 18-19 | 7 | 513 | no |
| [W3C](https://www.w3.org/news/) | EN draft publication date | ActivityPub | 1 | 48 | yes |
| [Django](https://www.djangoproject.com/weblog/) | ZH mentors post author | GSoC 2027 | 5 | 374 | yes |
| [Python](https://www.python.org/downloads/) | EN release schedule PEP | 3.14 | 11 | 990 | yes |
| [WordPress](https://wordpress.org/download/releases/) | ZH version release date | 7.1.5 | 3 | 311 | yes |

We checked NASA's number with the reading-time unit, not an arbitrary
digit in the response. The Fed anchor in this first diagnostic includes
meeting days learned during inspection; using just `March` from the task
in a later capture also missed. The 7/10 result did not need the filter.
Two initial views already contained a pair in a single existing name or
label (Django and Gutenberg).

### Is this only a pagination problem?

An operator-only build inspected the complete projected action list,
without delivering that list to a model. On a new capture with the
original 64-character limit, just two sites had an anchor and value
together in any branch: Met and Python, both at zero-based index 35.
Others had repeated navigation controls unrelated to the item, a unique
item link or no suitable link at all. Increasing the branch limit to 400
in another pass found three (Fed, Django and Python). Captures differed:
the Met had 195 actions in one and 391 in another. This is not a paired
estimate of the effect of increasing the limit.

### What if we start with the question instead?

On another same-pin probe, join the captured top-document text blocks
already used by `state_core::content` search, case-fold and collapse
whitespace. For the first four occurrences of each anchor (`March` for
the Fed), inspect 80 characters on either side. **9/10** contained the
value in at least one such window; with 200 characters, 10/10. In that
same capture only Python had the pair in any repeated-action branch.
This is exploratory retrieval with hand-picked terms, not solved QA.

- Met's short window includes another exhibition's closing date.
- The first `March` window at the Fed covers 2026. The requested 2025
  meeting is the second occurrence. It takes the larger window to reach
  the value. Finding a plausible date does not establish the year.
- Text blocks aggregate by owner. On Django, joining them placed an
  inline author after the publication date rather than after “Posted by”.
  Block order cannot be presented as a faithful transcript.

## Interrupted behavioral comparison

OpenCode 2.5.1, Chromium 155.0.8059.84, `opencode-go/deepseek-v4.1-flash`
and `opencode-go/qwen3.8-flash`, 10 steps, 150 seconds, seed 127. One
launch per site/model/arm, three Native workers and a separate serial
stock Browse 0.3.1 control with isolated profiles. No model substitution.
The provider's monthly limit interrupted 18 Native and 10 Browse runs,
including three after a tool call. All attempts were retained.

| Arm | Launched | Completed and reconciled | Exact text among completed | Expected value in reply and tool output |
|---|---:|---:|---:|---:|
| Native | 20 | 11 | 9 | 11 |
| Filtered | 20 | 11 | 9 | 11 |
| Browse | 20 | 10 | 9 | 10 |

Exact text ignores case and whitespace. The initial checker mistakenly
required a `navigate` tool for all arms, so it rejected all Browse
sessions. The table reports a separate answer audit. We verified the
requested URL in a completed Native navigation or Browse `tabs(new)`
call and checked the tool outputs for the expected value. This does
not prove how the agent arrived at the answer. In eight of eleven
completed filtered sessions some branch text appeared; none contained
the requested value.

Only six site/model triples completed in all arms: W3C and NASA on
Qwen; Fed, Academy, Nobel and WordPress on DeepSeek. In that order:

| Arm | Finished steps per task | Total | Calls |
|---|---|---:|---:|
| Native | 3, 3, 3, 8, 3, 4 | 24 | 19 |
| Filtered | 3, 3, 6, 10, 3, 4 | 29 | 25 |
| Browse | 4, 5, 8, 6, 4, 5 | 32 | 26 |

No speed or reliability ranking follows from these incomplete samples.
The complete operator check does reject the assumption that nearby
text on the first repeated actions generally delivers listing facts.
Keep that mechanism as a candidate for disambiguating controls. For
reading, next test whether an agent-supplied lookup term can retrieve
bounded evidence with its record and section boundaries intact.
