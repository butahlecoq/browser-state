# P2.1 — acknowledged page delivery (#233)

Hypothesis: a client retaining its latest materialized page can avoid
repeating identical rendered sections. Compare against [P1.2](observed-changes-2026-12-13.md)
(3/3, 67,564 recorded state tokens, five adjacent reads). No edits to
the benchmark harness to request reuse.

## Controlled evidence

The Chromium form scenario changed a select to `2`. `next` took 387
compact JSON bytes instead of 859 after reconstruction (472 bytes
saved, excluding the request and action evidence). The title changed,
and actions, entities and regions were reusable. A separate snapshot
confirmed all three sections, URL and title. That read was validation,
not part of reconstruction.

Two consecutive compact responses in the mock MCP test reconstructed
exactly against a separate full-delivery session. Expired, ambiguous,
dirty and partial contexts produced checkpoints. Lean checks the
section-copy law for arbitrary keys and values and demonstrates why
holding the wrong base breaks it. This is a byte comparison; it does
not predict provider token accounting. Retaining one materialized
set of sections costs memory even without adoption, and opted-in calls
also compute the ordinary delta eligibility check.
