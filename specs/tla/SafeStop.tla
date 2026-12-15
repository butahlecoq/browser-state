--------------------------- MODULE SafeStop ---------------------------
EXTENDS Naturals, Sequences
CONSTANT Fault

\* Two ordered one-use permissions. Evidence is sampled; Invalidate means
\* a KNOWN loss of authority, not a model of every possible page mutation.
VARIABLES phase, slot, evidence, sent, confirmed, reply, effect
vars == <<phase, slot, evidence, sent, confirmed, reply, effect>>
Terminal == {"before", "after", "exhausted"}
Bad == {"expired", "replaced", "ambiguous", "conflict", "gap", "stale"}
Init == /\ phase = "prepare" /\ slot = 1 /\ evidence = "none"
        /\ sent = <<>> /\ confirmed = 0 /\ reply = "none" /\ effect = "none"

Prepare == /\ phase = "prepare"
           /\ evidence' \in (Bad \ {"stale"}) \cup {"ready"}
           /\ phase' = "armed"
           /\ UNCHANGED <<slot, sent, confirmed, reply, effect>>

Invalidate == /\ phase = "armed" /\ evidence = "ready"
              /\ evidence' \in Bad
              /\ UNCHANGED <<phase, slot, sent, confirmed, reply, effect>>

\* Consume and mark pending in one transition. No response is required
\* for consumption. Keep evidence frozen as the witness at send time.
Send == /\ phase = "armed"
        /\ IF evidence = "ready" \/ (Fault = "stale" /\ evidence = "stale")
           THEN /\ phase' = "pending" /\ sent' = Append(sent, slot)
           ELSE /\ phase' = "before" /\ sent' = sent
        /\ UNCHANGED <<slot, evidence, confirmed, reply, effect>>

Reply == /\ phase = "pending"
         /\ reply' \in {"ack", "lost", "rejected", "wrongToken"}
         /\ phase' = IF reply' = "ack" THEN "verify"
                     ELSE IF Fault = "retry" /\ reply' = "lost" THEN "armed"
                     ELSE "after"
         /\ UNCHANGED <<slot, evidence, sent, confirmed, effect>>

Verify == /\ phase = "verify"
          /\ effect' \in {"verified", "false", "unknown", "late"}
          /\ IF effect' = "verified" \/ (Fault = "credit" /\ effect' = "unknown")
             THEN /\ confirmed' = confirmed + 1
                  /\ slot' = slot + 1
                  /\ phase' = IF slot = 2 THEN "exhausted" ELSE "prepare"
             ELSE /\ phase' = "after" /\ UNCHANGED <<confirmed, slot>>
          /\ UNCHANGED <<evidence, sent, reply>>

Work == Prepare \/ Send \/ Verify \/
        (IF Fault = "freeze" THEN (phase = "pending" /\ UNCHANGED vars) ELSE Reply)
Next == Work \/ Invalidate \/ (phase \in Terminal /\ UNCHANGED vars)
Spec == Init /\ [][Next]_vars /\ WF_vars(Work)
Grounded == phase = "pending" => evidence = "ready"
Ordered == /\ sent \in {<<>>, <<1>>, <<1,2>>}
           /\ confirmed <= Len(sent) /\ Len(sent) <= confirmed + 1
           /\ (phase = "before" => Len(sent) = confirmed)
           /\ (phase = "after" => Len(sent) = confirmed + 1)
           /\ (phase = "exhausted" => confirmed = 2)
NoRearm == reply = "lost" => phase = "after"
Verified == (phase \in {"prepare", "exhausted"} /\ confirmed > 0) =>
              (reply = "ack" /\ effect = "verified")
Stops == <>(phase \in Terminal)
=======================================================================
