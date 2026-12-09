---- MODULE Omissions ----
\* Protocol model for omission accounting.
\*
\* Every captured fact is either delivered or has an omission reason. A query
\* result must preserve the omission of every captured fact that matches the
\* query, even when that fact was not delivered. Truncation is a property of a
\* delivered fact and never counts as an omission.
\*
\* This models the ledger, not text clipping or capture completeness.

EXTENDS Naturals, FiniteSets

CONSTANTS
    Facts,
    Budget,
    Query,
    FindGuard,
    LossGuard,
    TerminalEnabled

ASSUME Facts # {} /\ Budget \in Nat /\ Query \subseteq Facts

Reason == {"budget", "omitted", "clipped"}

VARIABLES
    captured,
    delivered,
    omitted,
    truncated,
    findDelivered,
    findOmitted,
    done

vars == <<captured, delivered, omitted, truncated, findDelivered, findOmitted,
          done>>

Init ==
    /\ captured = Facts
    /\ delivered = {}
    /\ omitted = [f \in Facts |-> "budget"]
    /\ truncated = [f \in {} |-> "clipped"]
    /\ findDelivered = {}
    /\ findOmitted = [f \in ((captured \ delivered) \cap Query) |-> "omitted"]
    /\ done = FALSE

\* Deliver a bounded subset. `lost` is the silent-loss mutant: a fact removed
\* from both delivered and the omission domain.
Deliver ==
    /\ \E d \in SUBSET captured:
        /\ Cardinality(d) <= Budget
        /\ \E lost \in SUBSET (captured \ d):
            /\ LossGuard => lost = {}
            /\ delivered' = d
            /\ omitted' = [f \in (captured \ d) \ lost |-> "budget"]
            /\ truncated' = [f \in d |-> "clipped"]
            /\ findDelivered' = d \cap Query
            /\ findOmitted' =
                 [f \in ((captured \ d) \cap Query) |-> "omitted"]
            /\ UNCHANGED <<captured, done>>

\* Shorten a delivered fact. Truncation stays a subset of delivered.
Truncate ==
    /\ \E f \in delivered:
        /\ truncated' = [truncated EXCEPT ![f] = "clipped"]
        /\ UNCHANGED <<captured, delivered, omitted, findDelivered, findOmitted,
                       done>>

\* Find matching facts. `dropped` is the omission-drop mutant: a matching
\* omitted fact is removed from the query result.
Find ==
    /\ \E dropped \in SUBSET ((captured \ delivered) \cap Query):
        /\ FindGuard => dropped = {}
        /\ findDelivered' = delivered \cap Query
        /\ findOmitted' =
             [f \in ((captured \ delivered) \cap Query) \ dropped |-> "omitted"]
        /\ done' = (done \/ TerminalEnabled)
        /\ UNCHANGED <<captured, delivered, omitted, truncated>>

Next == Deliver \/ Truncate \/ Find

Spec == Init /\ [][Next]_vars /\ WF_vars(Find)

Liveness == <>done

TypeOK ==
    /\ captured \subseteq Facts
    /\ delivered \subseteq captured
    /\ DOMAIN omitted \subseteq captured \ delivered
    /\ \A f \in DOMAIN omitted: omitted[f] \in Reason
    /\ DOMAIN truncated \subseteq delivered
    /\ \A f \in DOMAIN truncated: truncated[f] \in Reason
    /\ findDelivered \subseteq captured
    /\ DOMAIN findOmitted \subseteq ((captured \ delivered) \cap Query)
    /\ \A f \in DOMAIN findOmitted: findOmitted[f] \in Reason
    /\ done \in BOOLEAN

Accounting ==
    /\ delivered \subseteq captured
    /\ DOMAIN omitted = captured \ delivered

NoSilentLoss ==
    captured = delivered \cup DOMAIN omitted

FindPreservesOmission ==
    \A f \in captured \cap Query:
        f \in findDelivered \/ f \in DOMAIN findOmitted

TruncationVisible ==
    DOMAIN truncated \subseteq delivered

NoPhantom ==
    findDelivered \subseteq captured

====
