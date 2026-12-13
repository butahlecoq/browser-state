---- MODULE Mirror ----
\* A checked leaf refresh consumes one generation. Facts 1,2 describe the
\* input, 3 is outside its scope. A full fallback can itself be incomplete.
EXTENDS Naturals
CONSTANTS GapGuard, EpochGuard, RemoveGuard
VARIABLES generation, ticket, doc, conn, gap, known, live, phase,
          delivered, omitted, fresh
vars == <<generation, ticket, doc, conn, gap, known, live, phase,
          delivered, omitted, fresh>>
All == {1, 2, 3}
Leaf == {1, 2}
Base == {1, 3}
EpochOK == doc = 1 /\ conn = 1
Eligible == /\ (GapGuard => ~gap)
            /\ (EpochGuard => EpochOK)
            /\ generation = ticket
            /\ Leaf \subseteq known

Init == /\ phase = "seed"
        /\ generation = 1 /\ ticket = 1
        /\ doc = 1 /\ conn = 1
        /\ gap = FALSE /\ known = All /\ live = Base
        /\ delivered = {} /\ omitted = {} /\ fresh = {}

Observe == /\ phase = "seed"
           /\ phase' = "check"
           /\ generation' \in 1..2
           /\ doc' \in 1..2 /\ conn' \in 1..2
           /\ gap' \in BOOLEAN
           /\ known' \in SUBSET All
           /\ live' \in SUBSET All
           /\ UNCHANGED <<ticket, delivered, omitted, fresh>>

Commit ==
    LET scope == IF Eligible THEN Leaf ELSE known
        additions == (live \cap scope) \ Base
        removals == IF RemoveGuard THEN Base \ (live \cap scope) ELSE {}
    IN /\ phase = "check"
       /\ phase' = IF Eligible THEN "patch" ELSE "full"
       /\ delivered' = IF Eligible THEN (Base \ removals) \cup additions
                                   ELSE live \cap known
       /\ fresh' = scope
       /\ omitted' = All \ scope
       /\ UNCHANGED <<ticket, generation, doc, conn, gap, known, live>>

Done == phase \in {"patch", "full"}
Next == Observe \/ Commit \/ (Done /\ UNCHANGED vars)
Spec == Init /\ [][Next]_vars /\ WF_vars(Observe) /\ WF_vars(Commit)
Progress == <>Done
NoCrossEpoch == phase = "patch" => EpochOK /\ generation = ticket
UnknownNotFresh == fresh \subseteq known
NoSilentOmission == Done => omitted = All \ fresh
FallbackOnGap == Done /\ (gap \/ ~(Leaf \subseteq known)) => phase = "full"
PatchSound == Done => delivered = (live \cap fresh)
====
