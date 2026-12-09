---- MODULE Batch ----
\* Protocol model for ordered batch actions.
\*
\* Fields are processed in order. A normal failure is reported and the batch
\* continues. An unknown dispatch stops later fields; they are not attempted and
\* are never dispatched. A field is `filled` only when its observed value equals
\* the requested value. The aggregate is `complete` only when every field is
\* filled, and `unknown` wins over every other aggregate.
\*
\* This models the batch protocol, not DOM input or validation rules.

EXTENDS Naturals, FiniteSets, Sequences

CONSTANTS
    Fields,
    Values,
    StopGuard,
    VerifyGuard,
    FinishEnabled,
    StutterEnabled

ASSUME Fields # {}

Status == {"pending", "filled", "failed", "unknown", "not_attempted"}
BatchStatus == {"pending", "complete", "partial", "failed", "unknown"}

Requested == [f \in Fields |-> "value"]

VARIABLES
    status,
    observed,
    attempts,
    history,
    stopped,
    batch,
    done

vars == <<status, observed, attempts, history, stopped, batch, done>>

Init ==
    /\ status = [f \in Fields |-> "pending"]
    /\ observed = [f \in Fields |-> "none"]
    /\ attempts = [f \in Fields |-> 0]
    /\ history = <<>>
    /\ stopped = FALSE
    /\ batch = "pending"
    /\ done = FALSE

\* Process the next field. The three branches are success, normal failure, and
\* an unknown send. StopGuard and VerifyGuard are the implementation guards the
\* mutant configs remove.
NextField ==
    /\ ~stopped
    /\ \E f \in Fields:
        /\ status[f] = "pending"
        /\ \/ /\ status' = [status EXCEPT ![f] = "filled"]
              /\ observed' = [observed EXCEPT
                                  ![f] = IF VerifyGuard THEN Requested[f] ELSE "wrong"]
              /\ stopped' = stopped
              /\ history' = Append(history, [field |-> f, outcome |-> "filled"])
           \/ /\ status' = [status EXCEPT ![f] = "failed"]
              /\ observed' = [observed EXCEPT ![f] = "none"]
              /\ stopped' = stopped
              /\ history' = Append(history, [field |-> f, outcome |-> "failed"])
           \/ /\ status' = [status EXCEPT ![f] = "unknown"]
              /\ observed' = [observed EXCEPT ![f] = "none"]
              /\ stopped' = StopGuard
              /\ history' = Append(history, [field |-> f, outcome |-> "unknown"])
        /\ attempts' = [attempts EXCEPT ![f] = attempts[f] + 1]
        /\ batch' = "pending"
        /\ UNCHANGED <<done>>

Aggregate(s) ==
    IF \E f \in Fields: s[f] = "unknown" THEN "unknown"
    ELSE IF \A f \in Fields: s[f] = "filled" THEN "complete"
    ELSE IF \E f \in Fields: s[f] = "filled" THEN "partial"
    ELSE "failed"

\* Finish the batch: every still-pending field becomes not_attempted.
Finish ==
    /\ FinishEnabled
    /\ ~done
    /\ (stopped \/ \A f \in Fields: status[f] # "pending")
    /\ LET final == [f \in Fields |->
                        IF status[f] = "pending" THEN "not_attempted" ELSE status[f]] IN
        /\ status' = final
        /\ batch' = Aggregate(final)
    /\ done' = TRUE
    /\ UNCHANGED <<observed, attempts, history, stopped>>

Next ==
    \/ NextField
    \/ Finish
    \/ (done /\ UNCHANGED vars)
    \/ (StutterEnabled /\ UNCHANGED vars)

Spec == Init /\ [][Next]_vars /\ WF_vars(NextField) /\ WF_vars(Finish)

Liveness == <>done

TypeOK ==
    /\ status \in [Fields -> Status]
    /\ observed \in [Fields -> Values \cup {"none"}]
    /\ attempts \in [Fields -> Nat]
    /\ history \in Seq([field : Fields, outcome : Status])
    /\ stopped \in BOOLEAN
    /\ batch \in BatchStatus
    /\ done \in BOOLEAN

OneOutcomePerField ==
    \A f \in Fields: status[f] \in Status

ReportCoversFields ==
    done => \A f \in Fields:
        status[f] \in {"filled", "failed", "unknown", "not_attempted"}

FilledVerified ==
    \A f \in Fields: status[f] = "filled" => observed[f] = Requested[f]

CompleteAllFilled ==
    batch = "complete" => \A f \in Fields: status[f] = "filled"

UnknownStops ==
    \A i, j \in 1..Len(history):
        i < j /\ history[i].outcome = "unknown" =>
            history[j].outcome \notin {"filled", "failed"}

NoRetryAfterUnknown ==
    \A f \in Fields: status[f] = "unknown" => attempts[f] = 1

====
