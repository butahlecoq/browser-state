------------------------ MODULE EvidenceBasis ------------------------
EXTENDS Naturals
CONSTANT Fault
VARIABLES sample, basis, gap
vars == <<sample, basis, gap>>
Leaves == {0, 1}
Init == /\ sample = {}
        /\ basis = {}
        /\ gap = FALSE

\* Two positive leaves of a conjunction. Missing means unknown.
\* Never accumulate witnesses over polls, including across a gap.
Poll == /\ sample' \in SUBSET Leaves
        /\ gap' \in BOOLEAN
        /\ basis' = IF gap' THEN {}
                    ELSE IF Fault = "accumulate" /\ basis # Leaves THEN basis \cup sample'
                    ELSE sample'
Spec == Init /\ [][Poll]_vars
SameSample == basis = Leaves => (~gap /\ sample = Leaves)
GapClears == gap => basis = {}
Complete == (~gap /\ sample = Leaves) => basis = Leaves
=====================================================================
