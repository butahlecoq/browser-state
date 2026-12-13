---- MODULE Selection ----
\* Two options can share the requested value. Only their identities
\* distinguish their labels. Zero denotes missing observation.
EXTENDS Naturals
CONSTANT Mutation
VARIABLES live, owner, usable, explicit, equal, label, effect
vars == <<live, owner, usable, explicit, equal, label, effect>>
Init == /\ live \in 0..2 /\ owner \in BOOLEAN /\ usable \in BOOLEAN
        /\ explicit \in BOOLEAN /\ equal \in BOOLEAN
        /\ label = 0 /\ effect = "pending"
Known == owner /\ usable /\ explicit /\ live # 0
Observe ==
    LET selected == IF Mutation = "default" /\ live = 0 THEN 1 ELSE live
        compare == (owner \/ Mutation = "replacement") /\ usable /\ explicit /\ selected # 0
    IN /\ effect = "pending"
       /\ label' = IF ~compare THEN 0 ELSE IF Mutation = "first" THEN 1 ELSE selected
       /\ effect' = IF ~compare THEN "unknown" ELSE IF equal THEN "match" ELSE "mismatch"
       /\ UNCHANGED <<live, owner, usable, explicit, equal>>
Next == Observe \/ (effect # "pending" /\ UNCHANGED vars)
Spec == Init /\ [][Next]_vars
Grounded == effect \in {"match","mismatch"} => Known
Exact == label # 0 => label = live
Verdict == effect # "pending" /\ Known =>
    effect = (IF equal THEN "match" ELSE "mismatch")
====
