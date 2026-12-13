---- MODULE Delta ----
\* Protocol model for post-action deltas.
\*
\* A delta is valid only for the observation base it names and the same
\* document/connection epoch. A stale base or a changed epoch must produce an
\* explicit checkpoint, never an applied patch. Every removed fact is named in
\* the removal set.
\*
\* This models the delta/checkpoint protocol, not diff size or DOM timing.

EXTENDS Naturals, FiniteSets

CONSTANTS
    Versions,
    Facts,
    StaleGuard,
    EpochGuard,
    RemovalGuard,
    AllowWrongBuild,
    AllowEpochChange,
    ApplyEnabled,
    StutterEnabled

ASSUME Versions # {} /\ Facts # {}

StateOf(v) ==
    IF v = 0 THEN Facts
    ELSE IF v = 1 THEN Facts \ {CHOOSE f \in Facts: TRUE}
    ELSE Facts

EpochOf(v) == IF v = 2 THEN 2 ELSE 1

VARIABLES
    base,
    current,
    deltaBase,
    deltaEpoch,
    epoch,
    changes,
    removals,
    deltaBuilt,
    result,
    status,
    applied

vars == <<base, current, deltaBase, deltaEpoch, epoch, changes, removals,
          deltaBuilt, result, status, applied>>

Init ==
    /\ base = 0
    /\ current = 1
    /\ deltaBase = 0
    /\ deltaEpoch = EpochOf(1)
    /\ epoch = EpochOf(1)
    /\ changes = {}
    /\ removals = {}
    /\ deltaBuilt = FALSE
    /\ result = {}
    /\ status = "none"
    /\ applied = FALSE

Build(b) ==
    /\ b \in Versions
    /\ (AllowWrongBuild \/ b = base)
    /\ deltaBase' = b
    /\ deltaEpoch' = EpochOf(current)
    /\ changes' = StateOf(current) \ StateOf(b)
    /\ removals' =
         IF RemovalGuard THEN StateOf(b) \ StateOf(current)
         ELSE (StateOf(b) \ StateOf(current)) \ {CHOOSE f \in Facts: TRUE}
    /\ deltaBuilt' = TRUE
    /\ result' = {}
    /\ status' = "none"
    /\ applied' = FALSE
    /\ UNCHANGED <<base, current, epoch>>

Apply ==
    /\ ApplyEnabled
    /\ deltaBuilt
    /\ IF (StaleGuard => deltaBase = base) /\ (EpochGuard => deltaEpoch = epoch)
       THEN /\ result' = (StateOf(base) \ removals) \cup changes
            /\ status' = "applied"
            /\ applied' = TRUE
       ELSE /\ result' = {}
            /\ status' = "checkpoint"
            /\ applied' = FALSE
    /\ UNCHANGED <<base, current, deltaBase, deltaEpoch, epoch, changes,
                   removals, deltaBuilt>>

BuildAny == \E b \in Versions: Build(b)
ChangeEpoch(v) ==
    /\ AllowEpochChange
    /\ v \in Versions
    /\ epoch' = EpochOf(v)
    /\ result' = {}
    /\ status' = "none"
    /\ applied' = FALSE
    /\ UNCHANGED <<base, current, deltaBase, deltaEpoch, changes, removals,
                   deltaBuilt>>
ChangeEpochAny == \E v \in Versions: ChangeEpoch(v)

Next ==
    \/ BuildAny
    \/ ChangeEpochAny
    \/ Apply
    \/ (StutterEnabled /\ UNCHANGED vars)

Spec == Init /\ [][Next]_vars /\ WF_vars(BuildAny) /\ SF_vars(Apply)

Liveness == <>(applied \/ (status = "checkpoint" /\ (deltaBase # base \/ deltaEpoch # epoch)))

TypeOK ==
    /\ base \in Versions
    /\ current \in Versions
    /\ deltaBase \in Versions
    /\ deltaEpoch \in 1..2
    /\ epoch \in 1..2
    /\ changes \subseteq Facts
    /\ removals \subseteq Facts
    /\ deltaBuilt \in BOOLEAN
    /\ result \subseteq Facts
    /\ status \in {"none", "checkpoint", "applied"}
    /\ applied \in BOOLEAN

ApplySound ==
    applied => result = StateOf(current)

StaleRejected ==
    status = "applied" /\ deltaBase # base => FALSE

NoCrossEpoch ==
    status = "applied" /\ deltaEpoch # epoch => FALSE

RemovalExplicit ==
    deltaBuilt => (StateOf(deltaBase) \ StateOf(current)) \subseteq removals

NoSilentDivergence ==
    status = "applied" => result = StateOf(current)

====
