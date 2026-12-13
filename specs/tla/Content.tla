---- MODULE Content ----
\* One sampled block. Unknown includes hidden and uncaptured text.
VARIABLES clean, sameOwner, old, new, result
CONSTANT Mutation
vars == <<clean, sameOwner, old, new, result>>
Values == {"A", "B", "unknown"}
Init == /\ clean \in BOOLEAN /\ sameOwner \in BOOLEAN
        /\ old \in Values /\ new \in Values /\ result = "pending"
Compare ==
    LET comparable == (sameOwner \/ Mutation = "replacement") /\ old # "unknown"
    IN /\ result = "pending"
       /\ result' = CASE ~clean -> "none"
                      [] new = "unknown" /\ Mutation # "absence" -> "none"
                      [] ~comparable -> "first_observed"
                      [] old # new -> "changed"
                      [] OTHER -> "none"
       /\ UNCHANGED <<clean, sameOwner, old, new>>
Next == Compare \/ (result # "pending" /\ UNCHANGED vars)
Spec == Init /\ [][Next]_vars
Positive == result \in {"changed", "first_observed"} => clean /\ new # "unknown"
Identity == result = "changed" => sameOwner /\ old # "unknown" /\ old # new
Delivered == clean /\ new # "unknown" /\ result # "pending" =>
    IF ~sameOwner \/ old = "unknown" THEN result = "first_observed"
    ELSE result = (IF old = new THEN "none" ELSE "changed")
====
