---- MODULE Refs ----
\* Protocol model for epoch-scoped node refs.
\*
\* A ref is valid only in the connection and document epoch that created it.
\* A document or connection change invalidates every earlier ref. Resolution
\* never crosses an epoch and never transfers a lookalike node's token to an
\* older ref.
\*
\* This models the protocol, not the browser. Capture, hit-testing and DOM
\* identity remain runtime concerns.

EXTENDS Naturals, FiniteSets

CONSTANTS
    Connections,
    Documents,
    Nodes,
    EpochGuard,
    LookalikeGuard,
    TerminalEnabled

ASSUME Connections # {} /\ Documents # {} /\ Nodes # {}

TokenType == Nodes \X Documents
RefType == [node : Nodes, conn : Connections, doc : Documents, token : TokenType]

VARIABLES
    conn,
    doc,
    refs,
    resolution,
    done,
    sawLookalike

vars == <<conn, doc, refs, resolution, done, sawLookalike>>

NewRefs(c, d) ==
    {[node |-> n, conn |-> c, doc |-> d, token |-> <<n, d>>] : n \in Nodes}

Init ==
    /\ conn = CHOOSE c \in Connections : TRUE
    /\ doc = CHOOSE d \in Documents : TRUE
    /\ refs = NewRefs(conn, doc)
    /\ resolution = [r \in refs |-> <<>>]
    /\ done = FALSE
    /\ sawLookalike = FALSE

\* A new document invalidates every earlier ref and adds refs for the new one.
NewDocument ==
    /\ \E d \in Documents \ {doc}:
        /\ doc' = d
        /\ refs' = refs \cup NewRefs(conn, d)
        /\ resolution' = [r \in refs \cup NewRefs(conn, d) |-> <<>>]
        /\ UNCHANGED <<conn, done, sawLookalike>>

\* A reconnect invalidates every earlier ref, even in the same document.
Reconnect ==
    /\ \E c \in Connections \ {conn}:
        /\ conn' = c
        /\ refs' = refs \cup NewRefs(c, doc)
        /\ resolution' = [r \in refs \cup NewRefs(c, doc) |-> <<>>]
        /\ UNCHANGED <<doc, done, sawLookalike>>

\* Resolve a ref. The epoch guard is the implementation check that must reject
\* a ref from an older connection or document.
Resolve(r) ==
    /\ r \in refs
    /\ (EpochGuard => (r.conn = conn /\ r.doc = doc))
    /\ resolution' = [resolution EXCEPT ![r] = r.token]
    /\ done' = (done \/ TerminalEnabled)
    /\ UNCHANGED <<conn, doc, refs, sawLookalike>>

ResolveAny == \E r \in refs: Resolve(r)

\* Resolve a current ref to a token. A lookalike must not inherit a token
\* different from the one recorded in the ref.
ResolveLookalike(r, t) ==
    /\ r \in refs
    /\ t \in TokenType
    /\ r.conn = conn
    /\ r.doc = doc
    /\ (LookalikeGuard => t = r.token)
    /\ resolution' = [resolution EXCEPT ![r] = t]
    /\ sawLookalike' = (sawLookalike \/ (t # r.token))
    /\ UNCHANGED <<conn, doc, refs, done>>

LookalikeAny == \E r \in refs, t \in TokenType: ResolveLookalike(r, t)

Next == NewDocument \/ Reconnect \/ ResolveAny \/ LookalikeAny

Spec == Init /\ [][Next]_vars /\ WF_vars(ResolveAny)

Liveness == <>done

TypeOK ==
    /\ conn \in Connections
    /\ doc \in Documents
    /\ refs \subseteq RefType
    /\ resolution \in [refs -> TokenType \cup {<<>>}]
    /\ done \in BOOLEAN
    /\ sawLookalike \in BOOLEAN

RefStaysInEpoch ==
    \A r \in refs: resolution[r] # <<>> => (r.conn = conn /\ r.doc = doc)

StaleNeverResolves ==
    \A r \in refs: r.doc # doc => resolution[r] = <<>>

NoLookalikeInheritance == sawLookalike = FALSE

====
