---- MODULE OwnerChanges ----
EXTENDS FiniteSets, Naturals
CONSTANT Mutation
VARIABLES before, after, complete, comparable, delivered, omitted, unresolved, done
vars == <<before, after, complete, comparable, delivered, omitted, unresolved, done>>
Owners == {1,2,3}
Missing == (before \ after) \cup (after \ before)
Eligible == IF complete /\ comparable THEN Missing ELSE {}
Init == /\ before \in SUBSET Owners /\ after \in SUBSET Owners
        /\ complete \in BOOLEAN /\ comparable \in BOOLEAN
        /\ delivered = {} /\ omitted = 0 /\ unresolved = 0 /\ done = FALSE
Compare ==
    LET candidates == IF (complete \/ Mutation = "partial") /\ comparable
                      THEN Missing ELSE {}
        first == IF candidates = {} THEN {} ELSE {CHOOSE i \in candidates : TRUE}
    IN /\ ~done /\ done' = TRUE /\ delivered' = first
       /\ omitted' = IF Mutation = "drop" THEN 0 ELSE Cardinality(candidates \ first)
       /\ unresolved' = IF comparable /\ ~complete THEN Cardinality(Missing) ELSE 0
       /\ UNCHANGED <<before, after, complete, comparable>>
Next == Compare \/ (done /\ UNCHANGED vars)
Spec == Init /\ [][Next]_vars
Sound == delivered \subseteq Eligible
Accounted == done /\ comparable =>
    /\ Cardinality(delivered) <= 1
    /\ Cardinality(delivered) + omitted + unresolved = Cardinality(Missing)
====
