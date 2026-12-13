---- MODULE ControlChanges ----
\* Two peers, one delivered slot. Missing facts are not false.
EXTENDS Naturals, FiniteSets
CONSTANT Mutation
VARIABLES phase, usable, same, before, after, sent, omitted, verified
vars == <<phase, usable, same, before, after, sent, omitted, verified>>
Peers == {1, 2}
Values == {"on", "off", "unknown"}
Known(i) == before[i] # "unknown" /\ after[i] # "unknown"
Changed == {i \in Peers : before[i] # after[i]}
\* usable abstracts observed clean captures, acknowledgement, no gap or
\* unknown dispatch. same includes connection, document, node and role.
Init == /\ phase = "compare" /\ usable \in BOOLEAN /\ same \in SUBSET Peers
        /\ before \in [Peers -> Values] /\ after \in [Peers -> Values]
        /\ sent = {} /\ omitted = 0 /\ verified = FALSE
Compare ==
    LET eligible == {i \in Changed : (usable \/ Mutation = "stale")
                       /\ (i \in same \/ Mutation = "identity")
                       /\ (Known(i) \/ Mutation = "missing")}
        first == IF eligible = {} THEN {} ELSE {CHOOSE i \in eligible : TRUE}
    IN /\ phase = "compare" /\ phase' = "done"
       /\ sent' = first /\ omitted' = Cardinality(eligible \ first)
       /\ verified' = (Mutation = "credit" /\ first # {})
       /\ UNCHANGED <<usable, same, before, after>>
Next == Compare \/ (phase = "done" /\ UNCHANGED vars)
Spec == Init /\ [][Next]_vars
Sound == \A i \in sent : usable /\ i \in same /\ Known(i) /\ before[i] # after[i]
NoCredit == ~verified
Accounted == phase = "done" =>
    /\ Cardinality(sent) <= 1
    /\ Cardinality(sent) + omitted =
       Cardinality({i \in same : usable /\ Known(i) /\ before[i] # after[i]})
====
