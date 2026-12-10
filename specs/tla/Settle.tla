---- MODULE Settle ----
\* Protocol model for a bounded per-document settle.
\*
\* A settle is sound only after a short quiet window in the current document.
\* A navigation invalidates the window. A timeout is not a settle. A settle
\* runs at most once per document and names the document it observed; it never
\* claims application completeness.
\*
\* This models the settle protocol, not network detection or wall-clock timing.

EXTENDS Naturals, FiniteSets, Sequences

CONSTANTS
    Docs,
    Quiet,
    MaxTime,
    SettleEnabled,
    TimeoutEnabled,
    SoundGuard,
    CrossDocGuard,
    OnceGuard,
    ResetOnNavigate,
    StutterEnabled

ASSUME Docs # {} /\ Quiet > 0 /\ MaxTime > 0

VARIABLES
    doc,
    time,
    samples,
    navigations,
    status,
    settledDoc,
    settleCount,
    done

vars == <<doc, time, samples, navigations, status, settledDoc, settleCount, done>>

Init ==
    /\ doc = CHOOSE d \in Docs: TRUE
    /\ time = 0
    /\ samples = <<>>
    /\ navigations = 0
    /\ status = "waiting"
    /\ settledDoc = CHOOSE d \in Docs: TRUE
    /\ settleCount = [d \in Docs |-> 0]
    /\ done = FALSE

Sample(dom, net, open) ==
    /\ status = "waiting"
    /\ time < MaxTime
    /\ dom \in BOOLEAN
    /\ net \in BOOLEAN
    /\ open \in BOOLEAN
    /\ time' = time + 1
    /\ samples' = Append(samples,
         [doc |-> doc, dom |-> dom, net |-> net, open |-> open])
    /\ UNCHANGED <<doc, navigations, status, settledDoc, settleCount, done>>

QuietWindow ==
    /\ Len(samples) >= Quiet
    /\ LET start == Len(samples) - Quiet + 1 IN
        /\ \A i \in start..Len(samples):
             /\ samples[i].dom
             /\ samples[i].net
             /\ ~samples[i].open
        /\ (CrossDocGuard => \A i \in start..Len(samples): samples[i].doc = doc)

Settle ==
    /\ SettleEnabled
    /\ status \in {"waiting", "settled"}
    /\ (SoundGuard => QuietWindow)
    /\ (OnceGuard => settleCount[doc] = 0)
    /\ status' = "settled"
    /\ settledDoc' = doc
    /\ settleCount' = [settleCount EXCEPT ![doc] = settleCount[doc] + 1]
    /\ done' = TRUE
    /\ UNCHANGED <<doc, time, samples, navigations>>

Navigate(d) ==
    /\ d \in Docs
    /\ d # doc
    /\ navigations < 2
    /\ doc' = d
    /\ navigations' = navigations + 1
    /\ IF ResetOnNavigate
       THEN /\ time' = 0
            /\ samples' = <<>>
            /\ status' = "waiting"
       ELSE /\ UNCHANGED <<time, samples, status>>
    /\ UNCHANGED <<settledDoc, settleCount, done>>

Timeout ==
    /\ TimeoutEnabled
    /\ status = "waiting"
    /\ time = MaxTime
    /\ status' = "timeout"
    /\ done' = TRUE
    /\ UNCHANGED <<doc, time, samples, navigations, settledDoc, settleCount>>

SampleAny == \E dom, net, open \in BOOLEAN: Sample(dom, net, open)
NavigateAny == \E d \in Docs: Navigate(d)

Next ==
    \/ SampleAny
    \/ NavigateAny
    \/ Settle
    \/ Timeout
    \/ (done /\ UNCHANGED vars)
    \/ (StutterEnabled /\ UNCHANGED vars)

Spec == Init /\ [][Next]_vars /\ SF_vars(Timeout) /\ WF_vars(SampleAny)

Liveness == <>done

TypeOK ==
    /\ doc \in Docs
    /\ time \in 0..MaxTime
    /\ navigations \in 0..2
    /\ samples \in Seq([doc : Docs, dom : BOOLEAN, net : BOOLEAN, open : BOOLEAN])
    /\ status \in {"waiting", "settled", "timeout"}
    /\ settledDoc \in Docs
    /\ settleCount \in [Docs -> Nat]
    /\ done \in BOOLEAN

SettleSound ==
    status = "settled" => QuietWindow

SettledFromCurrentDoc ==
    status = "settled" =>
        /\ \A i \in (Len(samples) - Quiet + 1)..Len(samples):
             samples[i].doc = doc
        /\ settledDoc = doc

NoCrossDoc == SettledFromCurrentDoc

TimeoutNotSuccess ==
    status = "timeout" => status # "settled"

OncePerDoc ==
    \A d \in Docs: settleCount[d] <= 1

NoGlobalReady ==
    status = "settled" => settledDoc = doc

====
