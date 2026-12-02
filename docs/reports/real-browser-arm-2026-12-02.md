# Real browser arm probe — 2026-12-02

Issue: [#61 S6.31 Run the state arm in a real browser profile](https://github.com/butahlecoq/browser-state/issues/61)

## Why

The state arm launched a fresh headless Chromium with a temporary profile. On
Booking that browser received an anti-bot challenge: empty title, `chal_t` URL,
two residual entities, and no search form. The native browse arm drives the real
paired browser, so the two surfaces were not comparable.

## Change

The adapter launch is configurable through general environment variables:

- `BROWSER_STATE_PROFILE` reuses a persistent user-data directory and does not
  delete it on exit;
- `BROWSER_STATE_HEADED` launches a headed browser, and fails explicitly when no
  display is available;
- `BROWSER_STATE_DISABLE_EXTENSIONS` suppresses extensions from the profile;
- `BROWSER_STATE_CDP_URL` attaches to an existing browser and leaves it running;
- `BROWSER_STATE_TARGET_URL` selects one page target by URL substring.

The capture request now names the selected page target, so another tab in an
attached browser is never merged into the delivered state. `live_compare.py`
accepts the same options and records the browser kind and reset limitation in
every attempt.

## Evidence

### Persistent profile on Booking

Command shape:

```bash
BROWSER_STATE_PROFILE=/tmp/browse-profile-key-1796034493 \
BROWSER_STATE_DISABLE_EXTENSIONS=1 \
BROWSER_STATE_USER_AGENT='Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/155.0.0.0 Safari/537.36' \
target/debug/state-harness --fact-set decision
```

`state_navigate` with `compact=true` on `https://www.booking.com` returned:

- title `Booking.com | Official site | The best hotels, flights, car rentals & accommodations`;
- URL `https://www.booking.com/`;
- `total_actions: 115`, five regions, no dirty scopes;
- region 1 contained `fill combobox "Enter destination"`, the date button,
  the travellers button, and `click button "Search"`.

The earlier fresh-profile run on the same site returned no actions and no search
form. The difference is the profile, not task logic; no task result is claimed.

### Attached browser with two tabs

A Chromium with `about:blank` and a second data-URL tab was launched with
`--remote-debugging-port=0`. The adapter attached through
`BROWSER_STATE_CDP_URL` and selected the second tab with
`BROWSER_STATE_TARGET_URL=second`.

- `state_navigate` returned `title: "external ok"` and the navigated data URL,
  not the `about:blank` tab;
- a second run with `BROWSER_STATE_TARGET_URL=no-such-tab` returned an error:
  `BROWSER_STATE_TARGET_URL "no-such-tab" matched no page target`, with the
  available page URLs listed.

## Limits

- A persistent profile reuses cookies, clearance, and history. It is a reset
  limitation and is not a fresh-context result.
- The probes validate the browser surface, not B1/B3 success; they carry no
  oracle check and are not part of a paired series.
- No headed launch was exercised: the runner environment has neither `DISPLAY`
  nor `WAYLAND_DISPLAY`.
- The temporary profile remains the default and is still removed on exit.
