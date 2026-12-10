---- MODULE Eval ----
\* Protocol model for explicit JavaScript evaluation.
\*
\* Evaluation is explicit, the default world is isolated, the result names the
\* world, a timeout after a possible side effect is unknown, and an unknown
\* evaluation is never blind-retried.
\*
\* This models the result/retry protocol, not JavaScript realms or DOM effects.

EXTENDS Naturals, FiniteSets

CONSTANTS
    Worlds,
    Outcomes,
    DefaultWorld,
    DefaultGuard,
    TimeoutGuard,
    RetryGuard,
    ExplicitGuard,
    TerminalEnabled,
    StutterEnabled

ASSUME Worlds # {} /\ Outcomes # {} /\ DefaultWorld \in Worlds

VARIABLES
    requested,
    actual,
    result,
    resultWorld,
    dispatch,
    retriedAfterUnknown,
    implicit,
    done

vars == <<requested, actual, result, resultWorld, dispatch,
          retriedAfterUnknown, implicit, done>>

Init ==
    /\ requested = "none"
    /\ actual = DefaultWorld
    /\ result = "none"
    /\ resultWorld = DefaultWorld
    /\ dispatch = "none"
    /\ retriedAfterUnknown = FALSE
    /\ implicit = FALSE
    /\ done = FALSE

Eval(w) ==
    /\ ExplicitGuard
    /\ w \in Worlds
    /\ requested' = w
    /\ actual' = w
    /\ resultWorld' = w
    /\ \E o \in Outcomes:
        /\ result' = o
        /\ dispatch' =
             IF o = "timeout"
             THEN IF TimeoutGuard THEN "unknown" ELSE "sent"
             ELSE "acknowledged"
    /\ retriedAfterUnknown' = FALSE
    /\ implicit' = FALSE
    /\ done' = (done \/ TerminalEnabled)

\* The forbidden implicit path: evaluation with no explicit request.
ImplicitEval ==
    /\ ~ExplicitGuard
    /\ requested' = "none"
    /\ actual' = DefaultWorld
    /\ result' = "ok"
    /\ resultWorld' = DefaultWorld
    /\ dispatch' = "acknowledged"
    /\ retriedAfterUnknown' = FALSE
    /\ implicit' = TRUE
    /\ done' = (done \/ TerminalEnabled)

Retry ==
    /\ ~RetryGuard
    /\ dispatch = "unknown"
    /\ retriedAfterUnknown' = TRUE
    /\ done' = (done \/ TerminalEnabled)
    /\ UNCHANGED <<requested, actual, result, resultWorld, dispatch, implicit>>

EvalAny == \E w \in Worlds: Eval(w)

Next ==
    \/ EvalAny
    \/ ImplicitEval
    \/ Retry
    \/ (StutterEnabled /\ UNCHANGED vars)

Spec == Init /\ [][Next]_vars /\ WF_vars(EvalAny)

Liveness == <>done

TypeOK ==
    /\ requested \in Worlds \cup {"none"}
    /\ actual \in Worlds
    /\ result \in Outcomes \cup {"none"}
    /\ resultWorld \in Worlds
    /\ dispatch \in {"none", "sent", "acknowledged", "unknown"}
    /\ retriedAfterUnknown \in BOOLEAN
    /\ implicit \in BOOLEAN
    /\ done \in BOOLEAN

DefaultIsolated ==
    requested = "none" => actual = "isolated"

WorldLabeled ==
    result # "none" => resultWorld = actual

TimeoutUnknown ==
    result = "timeout" => dispatch = "unknown"

NoBlindRetry ==
    retriedAfterUnknown = FALSE

ExplicitOnly ==
    implicit = FALSE

====
