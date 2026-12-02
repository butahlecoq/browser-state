# Consent seeds

These files are the recorded, minimal consent state both live arms start from.
They are operator data: never feed them to the agent as context.

| File | Origin | Cookies |
|---|---|---|
| `booking.json` | `https://www.booking.com/` | `OptanonAlertBoxClosed`, `OptanonConsent` |

`booking.json` was copied from the paired browse profile on 2026-12-01, after the
browser had reached the site root with the desktop user agent. The state arm
applies it through `BROWSER_STATE_COOKIE_SEED`; the browse profile already holds
the same values.

Only the consent cookies are kept. Do not add session, login, WAF, or
personalization cookies: the reset is consent-only, and the rest of the profile
and the agent session stay fresh.

A persistent `BROWSER_STATE_PROFILE` already carries its own consent and
clearance, so it does not need this seed. Reusing such a profile is recorded as
a reset limitation; the seed path describes a fresh profile, not a real-profile
arm. Regenerate the file by reading
`document.cookie` on the consented root and keeping the two `Optanon*` values.
