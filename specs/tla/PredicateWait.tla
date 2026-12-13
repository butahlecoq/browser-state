------------------------ MODULE PredicateWait ------------------------
EXTENDS Naturals
CONSTANT Fault
VARIABLES budget, sends, initial, sample, status
vars == <<budget, sends, initial, sample, status>>
Init == /\ budget = 3
        /\ initial \in 0..1
        /\ sends = initial
        /\ sample = "none"
        /\ status = "waiting"

\* A tick includes a completed capture. Zero means the deadline was
\* reached before evaluation finished. A gap breaks owner continuity.
Poll == /\ status = "waiting"
        /\ sample' \in {"true","false","unknown","gap","blocked"}
        /\ budget' = IF Fault = "freeze" THEN budget ELSE budget - 1
        /\ initial' = initial
        /\ sends' = IF Fault = "retry" THEN sends + 1 ELSE sends
        /\ status' = IF sample' = "gap"
                         \/ (sample' = "blocked" /\ Fault # "spin")
                         \/ (sample' = "unknown" /\ Fault = "premature")
                     THEN "inconclusive"
                     ELSE IF budget' = 0 /\ ~(Fault = "late" /\ sample' = "true")
                          THEN IF sample' = "unknown" THEN "inconclusive" ELSE "timeout"
                          ELSE IF sample' = "true" THEN "satisfied" ELSE "waiting"
Next == Poll \/ (status # "waiting" /\ UNCHANGED vars)
Spec == Init /\ [][Next]_vars /\ WF_vars(Poll)
NoRedispatch == sends = initial
Sound == status = "satisfied" => (sample = "true" /\ budget > 0)
GapStops == sample = "gap" => status = "inconclusive"
BlockedStops == sample = "blocked" => status = "inconclusive"
TransientContinues == (sample = "unknown" /\ budget > 0) => status = "waiting"
Liveness == <>(status # "waiting")
=====================================================================
