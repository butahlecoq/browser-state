import Std

/- A pin is an epoch-qualified physical binding, not a local action ID.
   The observer supplies exact admissible values only; a missing sample
   (including a continuity gap) must be recorded, not silently skipped. -/
namespace FieldDependencies

structure Binding where
  source : Nat
  target : Nat
  distinct : source ≠ target

structure Sample where
  valid : Bool
  read : Nat → Option String

def Sample.atPin (s : Sample) (pin : Nat) : Option String :=
  if s.valid then s.read pin else none

inductive Answer where
  | equal | different | gap
  deriving DecidableEq
open Answer

def compareValues : Option String → Option String → Answer
  | some x, some y => if x = y then equal else different
  | _, _ => gap

theorem exact (a b : Option String) :
    compareValues a b = equal ↔ ∃ v, a = some v ∧ b = some v := by
  cases a <;> cases b <;> simp [compareValues, eq_comm]

def snapshot (p : Binding) (initial now : Sample) :=
  compareValues (initial.atPin p.source) (now.atPin p.target)

def current (p : Binding) (now : Sample) :=
  snapshot p now now

-- Once a snapshot matches, equality now requires exactly one further fact.
theorem transfer (p : Binding) (initial now : Sample)
    (copied : snapshot p initial now = equal) :
    current p now = equal ↔ now.atPin p.source = initial.atPin p.source := by
  obtain ⟨v, src, dst⟩ := (exact _ _).mp copied
  unfold current snapshot
  rw [exact, src, dst]
  simp

theorem replaced (p : Binding) (now : Sample)
    (lost : now.atPin p.source = none ∨ now.atPin p.target = none) :
    current p now = gap := by
  unfold current snapshot
  rcases lost with h | h
  · simp [h, compareValues]
  · rw [h]; cases now.atPin p.source <;> rfl

-- Two independent bits suffice for a fixed dependency. The latest
-- mandatory sample is supplied separately so empty history cannot pass.
structure Flags where
  conflict : Bool
  missing : Bool
  deriving DecidableEq

def add (a : Answer) (rest : Flags) : Flags :=
  ⟨a == different || rest.conflict, a == gap || rest.missing⟩

def summarize (xs : List Answer) : Flags :=
  xs.foldr add ⟨false, false⟩

theorem faithful (xs : List Answer) :
    ((summarize xs).conflict ↔ different ∈ xs) ∧
    ((summarize xs).missing ↔ gap ∈ xs) := by
  induction xs with
  | nil => simp [summarize]
  | cons a xs ih =>
    change ((add a (summarize xs)).conflict ↔ _) ∧ ((add a (summarize xs)).missing ↔ _)
    cases a <;> simp [add, ih.1, ih.2]

-- Newest first: online update needs neither old values nor a replay.
theorem step (p : Binding) (past : List Sample) (now : Sample) :
    summarize ((now :: past).map (current p)) =
      add (current p now) (summarize (past.map (current p))) := rfl

-- All four reports are reachable even with the same successful last
-- sample. A single bit plus that last answer cannot recover both flags.
theorem reachable (f : Flags) :
    ∃ past, summarize (equal :: past) = f := by
  obtain ⟨c, m⟩ := f
  cases c <;> cases m
  · exact ⟨[], rfl⟩
  · exact ⟨[gap], rfl⟩
  · exact ⟨[different], rfl⟩
  · exact ⟨[different, gap], rfl⟩

theorem one_bit_insufficient (encode : List Answer → Bool) (decode : Bool → Flags) :
    ¬ ∀ past, decode (encode past) = summarize (equal :: past) := by
  intro correct
  obtain ⟨past, h⟩ := reachable ⟨!(decode false).conflict, !(decode true).missing⟩
  have impossible := (correct past).trans h
  cases b : encode past <;> rw [b] at impossible
  · simpa using congrArg Flags.conflict impossible
  · simpa using congrArg Flags.missing impossible

def maintained (p : Binding) (past : List Sample) (now : Sample) : Prop :=
  summarize ((now :: past).map (current p)) = ⟨false, false⟩

theorem sound (p : Binding) (past : List Sample) (now : Sample) :
    maintained p past now ↔ ∀ s ∈ now :: past, current p s = equal := by
  have clean (xs : List Answer) :
      summarize xs = ⟨false, false⟩ ↔ ∀ a ∈ xs, a = equal := by
    induction xs with
    | nil => simp [summarize]
    | cons a xs ih =>
      change add a (summarize xs) = _ ↔ _
      rw [List.forall_mem_cons, ← ih]
      cases a <;> cases summarize xs <;> simp [add]
  unfold maintained
  rw [clean]
  simp

private def pair (x y : String) : Sample :=
  ⟨true, fun i => some (if i = 0 then x else y)⟩

private def pins : Binding := ⟨0, 1, by decide⟩

-- The same endpoints can hide an intervening mismatch. If observed,
-- a later repair cannot erase it, even in the presence of a gap.
example : maintained pins [pair "a" "a"] (pair "a" "a") ∧
    summarize ([pair "a" "a", ⟨false, fun _ => none⟩, pair "a" "b",
      pair "a" "a"].map (current pins)) = ⟨true, true⟩ := by
  constructor <;> rfl

-- A stale copy passes the snapshot. A synchronized update passes current
-- equality but no longer matches the original value.
example : snapshot pins (pair "a" "a") (pair "b" "a") = equal ∧
    current pins (pair "b" "a") = different ∧
    snapshot pins (pair "a" "a") (pair "b" "b") = different ∧
    current pins (pair "b" "b") = equal := by decide

-- No decision based solely on a successful history can classify equality
-- at a later dispatch in all continuations, even with no missing values.
theorem no_future_oracle (predict : List Sample → Sample → Bool)
    (past : List Sample) (now : Sample) (ok : maintained pins past now) :
    ∃ later, maintained pins past now ∧
      predict past now ≠ decide (current pins later = equal) := by
  cases h : predict past now
  · exact ⟨pair "a" "a", ok, by decide⟩
  · exact ⟨pair "a" "b", ok, by decide⟩

end FieldDependencies
