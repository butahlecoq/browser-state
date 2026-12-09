---- MODULE Dispatch ----
\* Protocol model for action dispatch and effect status.
\*
\* Dispatch and effect are separate axes. A lost response after a possible send
\* is unknown and is terminal for that attempt; it is never blind-retried.
\* A retry from not_sent is allowed only after validation.
\*
\* This models the protocol, not input delivery, hit-testing or DOM effects.

EXTENDS Naturals, FiniteSets, Sequences

CONSTANTS
    Actions,
    RetryGuard,
    ValidationGuard,
    EffectEnabled,
    AckEnabled,
    StutterEnabled

ASSUME Actions # {}

Status == {"not_sent", "sent", "acknowledged", "unknown"}
EffectStatus == {"pending", "satisfied", "unsatisfied", "timeout"}
Outcome == {"satisfied", "unsatisfied", "timeout"}

VARIABLES
    dispatch,
    effect,
    validated,
    failed,
    retries,
    retriedAfterUnknown,
    retriedWithoutValidation,
    history,
    done

vars == <<dispatch, effect, validated, failed, retries,
          retriedAfterUnknown, retriedWithoutValidation, history, done>>

Init ==
    /\ dispatch = [a \in Actions |-> "not_sent"]
    /\ effect = [a \in Actions |-> "pending"]
    /\ validated = [a \in Actions |-> FALSE]
    /\ failed = [a \in Actions |-> FALSE]
    /\ retries = [a \in Actions |-> 0]
    /\ retriedAfterUnknown = [a \in Actions |-> FALSE]
    /\ retriedWithoutValidation = [a \in Actions |-> FALSE]
    /\ history = [a \in Actions |-> <<>>]
    /\ done = FALSE

Validate(a) ==
    /\ a \in Actions
    /\ dispatch[a] = "not_sent"
    /\ validated' = [validated EXCEPT ![a] = TRUE]
    /\ UNCHANGED <<dispatch, effect, failed, retries,
                   retriedAfterUnknown, retriedWithoutValidation, history,
                   done>>

Dispatch(a) ==
    /\ a \in Actions
    /\ dispatch[a] = "not_sent"
    /\ validated[a]
    /\ dispatch' = [dispatch EXCEPT ![a] = "sent"]
    /\ validated' = [validated EXCEPT ![a] = FALSE]
    /\ history' = [history EXCEPT ![a] = Append(@, "sent")]
    /\ UNCHANGED <<effect, failed, retries, retriedAfterUnknown,
                   retriedWithoutValidation, done>>

\* A pre-send failure leaves the action not_sent and consumes its validation.
\* At most one such failure is modeled per action so liveness is not starved.
FailBeforeSend(a) ==
    /\ a \in Actions
    /\ dispatch[a] = "not_sent"
    /\ validated[a]
    /\ ~failed[a]
    /\ failed' = [failed EXCEPT ![a] = TRUE]
    /\ validated' = [validated EXCEPT ![a] = FALSE]
    /\ history' = [history EXCEPT ![a] = Append(@, "not_sent")]
    /\ UNCHANGED <<dispatch, effect, retries, retriedAfterUnknown,
                   retriedWithoutValidation, done>>

Ack(a) ==
    /\ a \in Actions
    /\ AckEnabled
    /\ dispatch[a] = "sent"
    /\ dispatch' = [dispatch EXCEPT ![a] = "acknowledged"]
    /\ history' = [history EXCEPT ![a] = Append(@, "acknowledged")]
    /\ UNCHANGED <<effect, validated, failed, retries,
                   retriedAfterUnknown, retriedWithoutValidation, done>>

Lose(a) ==
    /\ a \in Actions
    /\ dispatch[a] = "sent"
    /\ dispatch' = [dispatch EXCEPT ![a] = "unknown"]
    /\ history' = [history EXCEPT ![a] = Append(@, "unknown")]
    /\ UNCHANGED <<effect, validated, failed, retries,
                   retriedAfterUnknown, retriedWithoutValidation, done>>

\* The effect is an independent axis: it may be satisfied after a sent,
\* acknowledged or unknown dispatch.
Effect(a) ==
    /\ a \in Actions
    /\ EffectEnabled
    /\ dispatch[a] \in {"sent", "acknowledged", "unknown"}
    /\ effect[a] = "pending"
    /\ \E o \in Outcome:
        effect' = [effect EXCEPT ![a] = o]
    /\ UNCHANGED <<dispatch, validated, failed, retries,
                   retriedAfterUnknown, retriedWithoutValidation, history,
                   done>>

Retry(a) ==
    /\ a \in Actions
    /\ Len(history[a]) > 0
    /\ dispatch[a] \in {"not_sent", "unknown"}
    /\ (RetryGuard => dispatch[a] = "not_sent")
    /\ (dispatch[a] = "not_sent" => (ValidationGuard => validated[a]))
    /\ retriedAfterUnknown' =
         [retriedAfterUnknown EXCEPT
             ![a] = retriedAfterUnknown[a] \/ (dispatch[a] = "unknown")]
    /\ retriedWithoutValidation' =
         [retriedWithoutValidation EXCEPT
             ![a] = retriedWithoutValidation[a] \/
                    (dispatch[a] = "not_sent" /\ ~validated[a])]
    /\ dispatch' = [dispatch EXCEPT ![a] = "sent"]
    /\ validated' = [validated EXCEPT ![a] = FALSE]
    /\ retries' = [retries EXCEPT ![a] = @ + 1]
    /\ history' = [history EXCEPT ![a] = Append(@, "sent")]
    /\ UNCHANGED <<effect, failed, done>>

Finish ==
    /\ ~done
    /\ \A a \in Actions:
         dispatch[a] \in {"acknowledged", "unknown"} /\ effect[a] # "pending"
    /\ done' = TRUE
    /\ UNCHANGED <<dispatch, effect, validated, failed, retries,
                   retriedAfterUnknown, retriedWithoutValidation, history>>

Next ==
    \/ \E a \in Actions:
         Validate(a) \/ Dispatch(a) \/ FailBeforeSend(a) \/ Ack(a) \/
         Lose(a) \/ Effect(a) \/ Retry(a)
    \/ Finish
    \/ (done /\ UNCHANGED vars)
    \/ (StutterEnabled /\ UNCHANGED vars)

Fairness ==
    /\ \A a \in Actions:
         WF_vars(Validate(a)) /\ WF_vars(Dispatch(a)) /\
         WF_vars(FailBeforeSend(a)) /\ WF_vars(Ack(a)) /\ WF_vars(Lose(a)) /\
         WF_vars(Effect(a)) /\ WF_vars(Retry(a))
    /\ WF_vars(Finish)

Spec == Init /\ [][Next]_vars /\ Fairness

Liveness == <>done

TypeOK ==
    /\ dispatch \in [Actions -> Status]
    /\ effect \in [Actions -> EffectStatus]
    /\ validated \in [Actions -> BOOLEAN]
    /\ failed \in [Actions -> BOOLEAN]
    /\ retries \in [Actions -> Nat]
    /\ retriedAfterUnknown \in [Actions -> BOOLEAN]
    /\ retriedWithoutValidation \in [Actions -> BOOLEAN]
    /\ history \in [Actions -> Seq(Status)]
    /\ done \in BOOLEAN

NoRetryAfterSend ==
    \A a \in Actions:
        \A i, j \in 1..Len(history[a]):
            (i < j /\ history[a][i] = "unknown") => history[a][j] # "sent"

UnknownTerminal ==
    \A a \in Actions:
        \A i \in 1..Len(history[a]):
            history[a][i] = "unknown" => i = Len(history[a])

EffectIndependent ==
    \A a \in Actions:
        effect[a] = "satisfied" =>
            dispatch[a] \in {"sent", "acknowledged", "unknown"}

EffectOnlyAfterSend ==
    \A a \in Actions:
        effect[a] # "pending" => dispatch[a] # "not_sent"

NotSentMayRetryOnlyAfterValidation ==
    \A a \in Actions: retriedWithoutValidation[a] = FALSE

====
