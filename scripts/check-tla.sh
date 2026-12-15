#!/usr/bin/env bash
# Model-check the protocol specs in specs/tla/ with TLC.
#
# Baselines must pass. Mutants remove one guard each and must be rejected with
# the named invariant or liveness property. A mutant that passes means the
# corresponding spec no longer checks the working pattern.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SPEC_DIR="$ROOT/specs/tla"

JAR_VERSION="v1.8.0"
JAR_SHA256="28db9aefb82351b746c3d87cfab58a9c82ae704ebcc9ee7544b79e68462d6f1b"
JAR_URL="https://github.com/tlaplus/tlaplus/releases/download/${JAR_VERSION}/tla2tools.jar"
CACHE_DIR="${TLA_CACHE_DIR:-${XDG_CACHE_HOME:-$HOME/.cache}/tla2tools}"
JAR="${TLA2TOOLS_JAR:-$CACHE_DIR/tla2tools.jar}"
JAVA_BIN="${JAVA_BIN:-java}"

if ! command -v "$JAVA_BIN" >/dev/null 2>&1; then
    echo "error: Java 17+ is required to run TLC." >&2
    echo "       Install a JDK (mise install, or set JAVA_BIN)." >&2
    exit 1
fi

if [ ! -f "$JAR" ]; then
    echo "downloading tla2tools ${JAR_VERSION} to ${JAR}" >&2
    mkdir -p "$(dirname "$JAR")"
    tmp="${JAR}.tmp.$$"
    trap 'rm -f "$tmp"' EXIT
    curl -fsSL -o "$tmp" "$JAR_URL"
    mv "$tmp" "$JAR"
    trap - EXIT
fi

echo "${JAR_SHA256}  ${JAR}" | sha256sum -c - >/dev/null
echo "TLC ${JAR_VERSION}: $(basename "$JAR") checksum verified"

mkdir -p "$ROOT/target"
WORK="$(mktemp -d "$ROOT/target/tla-check.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT
cp "$SPEC_DIR"/*.tla "$SPEC_DIR"/*.cfg "$WORK"/
mkdir -p "$WORK/meta"

run_tlc() {
    local cfg="$1"
    local module="$2"
    ( cd "$WORK" && "$JAVA_BIN" -cp "$JAR" tlc2.TLC \
        -workers 1 -config "$cfg" -metadir "$WORK/meta" "$module" )
}

baselines=0
mutants=0

baseline() {
    local cfg="$1"
    local module="$2"
    local log="$WORK/${cfg}.log"
    if run_tlc "$cfg" "$module" >"$log" 2>&1; then
        ((baselines += 1))
        echo "PASS baseline ${cfg}"
    else
        echo "FAIL baseline ${cfg}" >&2
        cat "$log" >&2
        exit 1
    fi
}

mutant() {
    local cfg="$1"
    local module="$2"
    local expected="$3"
    local log="$WORK/${cfg}.log"
    if run_tlc "$cfg" "$module" >"$log" 2>&1; then
        echo "FAIL mutant ${cfg}: TLC accepted a removed guard" >&2
        cat "$log" >&2
        exit 1
    fi
    local matched
    matched="$(grep -E "$expected" "$log" | head -n 1 || true)"
    if [ -z "$matched" ]; then
        echo "FAIL mutant ${cfg}: expected rejection matching '${expected}'" >&2
        cat "$log" >&2
        exit 1
    fi
    ((mutants += 1))
    echo "PASS mutant ${cfg}: ${matched}"
}

baseline Refs.cfg Refs.tla
baseline Dispatch.cfg Dispatch.tla
baseline Omissions.cfg Omissions.tla
baseline Batch.cfg Batch.tla
baseline Delta.cfg Delta.tla
baseline Domain.cfg Domain.tla
baseline Settle.cfg Settle.tla
baseline PredicateWait.cfg PredicateWait.tla
baseline EvidenceBasis.cfg EvidenceBasis.tla
baseline Eval.cfg Eval.tla
baseline Mirror.cfg Mirror.tla
baseline ControlChanges.cfg ControlChanges.tla
baseline OwnerChanges.cfg OwnerChanges.tla
mutant OwnerPartial.cfg OwnerChanges.tla "Invariant Sound is violated"
mutant OwnerDrop.cfg OwnerChanges.tla "Invariant Accounted is violated"
baseline Focus.cfg Focus.tla
baseline Content.cfg Content.tla
baseline Selection.cfg Selection.tla
baseline SafeStop.cfg SafeStop.tla
mutant SafeStopStale.cfg SafeStop.tla "Invariant Grounded is violated"
mutant SafeStopRetry.cfg SafeStop.tla "Invariant NoRearm is violated"
mutant SafeStopCredit.cfg SafeStop.tla "Invariant Verified is violated"
mutant SafeStopNoProgress.cfg SafeStop.tla "Temporal property Stops was violated"

mutant SelectionDefaultMutant.cfg Selection.tla "Invariant Grounded is violated"
mutant SelectionReplacementMutant.cfg Selection.tla "Invariant Grounded is violated"
mutant SelectionFirstMutant.cfg Selection.tla "Invariant Exact is violated"

mutant ContentReplacementMutant.cfg Content.tla "Invariant Identity is violated"
mutant ContentAbsenceMutant.cfg Content.tla "Invariant Positive is violated"

mutant FocusActionsMutant.cfg Focus.tla "Invariant Delivered is violated"
mutant FocusAmbiguousMutant.cfg Focus.tla "Invariant Sound is violated"

mutant ControlStaleMutant.cfg ControlChanges.tla "Invariant Sound is violated"
mutant ControlIdentityMutant.cfg ControlChanges.tla "Invariant Sound is violated"
mutant ControlMissingMutant.cfg ControlChanges.tla "Invariant Sound is violated"
mutant ControlCreditMutant.cfg ControlChanges.tla "Invariant NoCredit is violated"

mutant MirrorGapMutant.cfg Mirror.tla "Invariant FallbackOnGap is violated"
mutant MirrorEpochMutant.cfg Mirror.tla "Invariant NoCrossEpoch is violated"
mutant MirrorRemovalMutant.cfg Mirror.tla "Invariant PatchSound is violated"

mutant RefsEpochMutant.cfg Refs.tla \
    "Invariant (RefStaysInEpoch|StaleNeverResolves) is violated"
mutant RefsLookalikeMutant.cfg Refs.tla \
    "Invariant NoLookalikeInheritance is violated"
mutant RefsNoProgress.cfg Refs.tla \
    "Temporal property Liveness was violated"
mutant DispatchRetryUnknownMutant.cfg Dispatch.tla \
    "Invariant (NoRetryAfterSend|UnknownTerminal) is violated"
mutant DispatchRetryUnvalidatedMutant.cfg Dispatch.tla \
    "Invariant NotSentMayRetryOnlyAfterValidation is violated"
mutant DispatchNoProgress.cfg Dispatch.tla \
    "Temporal property Liveness was violated"
mutant OmissionsDropMutant.cfg Omissions.tla \
    "Invariant FindPreservesOmission is violated"
mutant OmissionsLossMutant.cfg Omissions.tla \
    "Invariant (Accounting|NoSilentLoss) is violated"
mutant OmissionsNoProgress.cfg Omissions.tla \
    "Temporal property Liveness was violated"
mutant BatchUnknownContinuesMutant.cfg Batch.tla \
    "Invariant UnknownStops is violated"
mutant BatchUnverifiedMutant.cfg Batch.tla \
    "Invariant FilledVerified is violated"
mutant BatchNoProgress.cfg Batch.tla \
    "Temporal property Liveness was violated"
mutant DeltaStaleMutant.cfg Delta.tla \
    "Invariant StaleRejected is violated"
mutant DeltaEpochMutant.cfg Delta.tla \
    "Invariant NoCrossEpoch is violated"
mutant DeltaRemovalMutant.cfg Delta.tla \
    "Invariant RemovalExplicit is violated"
mutant DeltaNoProgress.cfg Delta.tla \
    "Temporal property Liveness was violated"
mutant DomainSelectMutant.cfg Domain.tla \
    "Invariant (SuccessInDomain|MutationInDomain) is violated"
mutant DomainOfferMutant.cfg Domain.tla \
    "Invariant MissReportsDomain is violated"
mutant DomainStaleMutant.cfg Domain.tla \
    "Invariant StaleNotOffered is violated"
mutant DomainNoProgress.cfg Domain.tla \
    "Temporal property Liveness was violated"
mutant PredicateWaitRetry.cfg PredicateWait.tla \
    "Invariant NoRedispatch is violated"
mutant PredicateWaitLate.cfg PredicateWait.tla \
    "Invariant Sound is violated"
mutant PredicateWaitFreeze.cfg PredicateWait.tla \
    "Temporal property Liveness was violated"
mutant PredicateWaitSpin.cfg PredicateWait.tla \
    "Invariant BlockedStops is violated"
mutant PredicateWaitPremature.cfg PredicateWait.tla \
    "Invariant TransientContinues is violated"
mutant EvidenceAccumulate.cfg EvidenceBasis.tla \
    "Invariant SameSample is violated"
mutant SettleUnsoundMutant.cfg Settle.tla \
    "Invariant SettleSound is violated"
mutant SettleCrossDocMutant.cfg Settle.tla \
    "Invariant NoCrossDoc is violated"
mutant SettleTwiceMutant.cfg Settle.tla \
    "Invariant OncePerDoc is violated"
mutant SettleNoProgress.cfg Settle.tla \
    "Temporal property Liveness was violated"
mutant EvalDefaultMutant.cfg Eval.tla \
    "Invariant DefaultIsolated is violated"
mutant EvalTimeoutMutant.cfg Eval.tla \
    "Invariant TimeoutUnknown is violated"
mutant EvalRetryMutant.cfg Eval.tla \
    "Invariant NoBlindRetry is violated"
mutant EvalImplicitMutant.cfg Eval.tla \
    "Invariant ExplicitOnly is violated"
mutant EvalNoProgress.cfg Eval.tla \
    "Temporal property Liveness was violated"

echo "TLA+ checks passed: ${baselines} baselines, ${mutants} mutants rejected"
