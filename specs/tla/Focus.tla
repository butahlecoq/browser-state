---- MODULE Focus ----
\* Post-capture AX evidence. Two actions can name one node, and the
\* non-actionable document root may be focused alongside a control.
EXTENDS Naturals, FiniteSets
CONSTANT Mutation
VARIABLES flags, fresh, result, done
vars == <<flags, fresh, result, done>>
Nodes == {"root", "field", "button"}
Actions == 1..3
Target(a) == IF a = 3 THEN "button" ELSE "field"
Positive == {a \in Actions : flags[Target(a)] = "yes"}
Controls == {Target(a) : a \in Positive}
Init == /\ flags \in [Nodes -> {"yes", "no", "missing"}]
        /\ fresh \in BOOLEAN /\ result = 0 /\ done = FALSE
Observe ==
    LET unique == IF Mutation = "actions" THEN Cardinality(Positive) = 1
                  ELSE Cardinality(Controls) = 1
        eligible == fresh /\ Positive # {} /\ (unique \/ Mutation = "ambiguous")
    IN /\ ~done /\ done' = TRUE
       /\ result' = IF eligible THEN CHOOSE a \in Positive : TRUE ELSE 0
       /\ UNCHANGED <<flags, fresh>>
Next == Observe \/ (done /\ UNCHANGED vars)
Spec == Init /\ [][Next]_vars
Sound == result # 0 => fresh /\ result \in Positive /\ Controls = {Target(result)}
Delivered == (done /\ fresh /\ Cardinality(Controls) = 1) => result # 0
====
