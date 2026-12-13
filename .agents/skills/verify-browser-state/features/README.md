# Browser-state verification map

Run [Launch and Doctor](../SKILL.md) first. Use the repository root for all
commands. Each command creates fresh fixture data. The scenarios resolve
controls by delivered name and action kind; IDs come from that run only.

- [Search](search.md): find, enumerate and expand Amount.
- [Choice](choice.md): select an available value and reject invalid ones.
- [Delayed effects](late.md): refresh, wait, time out and settle.
- [Tabs](tabs.md): switch, reject a stale action and close.

Run every entry point in the selected file. Pair each sub-feature ID with
its transcript path and observable result. A missing fixture, skipped test
or absent control fails that journey: record the command and reason under
Gotchas, without substituting another path. Keep the four sections in each
feature file when extending this map.
