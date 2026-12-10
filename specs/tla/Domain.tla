---- MODULE Domain ----
\* Protocol model for a native select's argument domain.
\*
\* A successful selection is a member of the observed domain. A miss leaves the
\* value unchanged and reports the observed domain, not a fabricated option. A
\* stale domain is not offered as current.
\*
\* This models the option domain, not browser select semantics or disabled
\* computation.

EXTENDS Naturals, FiniteSets

CONSTANTS
    Epochs,
    Options,
    Domain,
    NextDomain,
    Requests,
    DomainGuard,
    OfferGuard,
    FreshGuard,
    TerminalEnabled

ASSUME Epochs # {} /\ Domain \subseteq Options /\ NextDomain \subseteq Options
ASSUME Requests \subseteq Options \cup {"none"}

DomainOf(e) == IF e = 0 THEN Domain ELSE NextDomain

VARIABLES
    epoch,
    domain,
    value,
    result,
    offered,
    offeredEpoch,
    mutated,
    done

vars == <<epoch, domain, value, result, offered, offeredEpoch, mutated, done>>

Init ==
    /\ epoch = 0
    /\ domain = Domain
    /\ value = "none"
    /\ result = "none"
    /\ offered = {}
    /\ offeredEpoch = 0
    /\ mutated = FALSE
    /\ done = FALSE

Refresh(e) ==
    /\ e \in Epochs
    /\ epoch' = e
    /\ domain' = DomainOf(e)
    /\ result' =
         IF FreshGuard THEN "none"
         ELSE IF result = "miss" THEN "miss"
         ELSE "none"
    /\ IF FreshGuard
       THEN /\ offered' = {}
            /\ offeredEpoch' = 0
       ELSE /\ UNCHANGED <<offered, offeredEpoch>>
    /\ mutated' = FALSE
    /\ UNCHANGED <<value, done>>

Select(v) ==
    /\ v \in Requests
    /\ \/ /\ v \in domain
          /\ value' = v
          /\ result' = "selected"
          /\ offered' = {}
          /\ mutated' = TRUE
       \/ /\ v \notin domain
          /\ value' = value
          /\ result' = "miss"
          /\ offered' = IF OfferGuard THEN domain ELSE {}
          /\ mutated' = FALSE
       \/ /\ ~DomainGuard
          /\ v \notin domain
          /\ value' = v
          /\ result' = "selected"
          /\ offered' = {}
          /\ mutated' = TRUE
    /\ offeredEpoch' = epoch
    /\ done' = (done \/ TerminalEnabled)
    /\ UNCHANGED <<epoch, domain>>

SelectAny == \E v \in Requests: Select(v)
RefreshAny == \E e \in Epochs: Refresh(e)

Next == SelectAny \/ RefreshAny

Spec == Init /\ [][Next]_vars /\ WF_vars(SelectAny)

Liveness == <>done

TypeOK ==
    /\ epoch \in Epochs
    /\ domain \subseteq Options
    /\ value \in Requests \cup {"none"}
    /\ result \in {"none", "selected", "miss"}
    /\ offered \subseteq Options
    /\ offeredEpoch \in Epochs \cup {0}
    /\ mutated \in BOOLEAN
    /\ done \in BOOLEAN

SuccessInDomain ==
    result = "selected" => value \in domain

MutationInDomain ==
    mutated => value \in domain

MissReportsDomain ==
    result = "miss" => offered = DomainOf(offeredEpoch)

NoFabricatedOption ==
    offered \subseteq DomainOf(offeredEpoch)

StaleNotOffered ==
    result = "miss" => offeredEpoch = epoch

====
