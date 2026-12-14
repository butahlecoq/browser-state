import Std

/- A witness at one observation, not a certificate of future readiness.
   The capture layer must supply the original material identity (including
   epochs), comparable evidence and exact enabled matches. -/
namespace TemporalQA

structure Sample where
  identity : Nat
  comparable : Bool
  elapsed : Nat
  pageText : Bool
  matchesInControl : List String

def witness (original deadline : Nat) (wanted : String) (s : Sample) : Prop :=
  s.identity = original ∧ s.comparable = true ∧ s.elapsed < deadline ∧
  wanted ∈ s.matchesInControl

theorem reject_replacement {original deadline : Nat} {wanted : String} {s : Sample}
    (replaced : s.identity ≠ original) : ¬ witness original deadline wanted s :=
  fun h => replaced h.1

theorem reject_gap {original deadline : Nat} {wanted : String} {s : Sample}
    (gap : s.comparable = false) : ¬ witness original deadline wanted s := by
  simp [witness, gap]

theorem reject_late {original deadline : Nat} {wanted : String} {s : Sample}
    (late : deadline ≤ s.elapsed) : ¬ witness original deadline wanted s :=
  fun h => Nat.not_lt_of_ge late h.2.2.1

theorem text_is_insufficient (wanted : String) :
    ∃ s : Sample, s.pageText = true ∧ ¬ witness 0 1 wanted s := by
  exact ⟨⟨0, true, 0, true, []⟩, rfl, by simp [witness]⟩

-- For every finite number of identical samples there are two futures
-- consistent with that prefix, even with no gaps or identity changes.
theorem quiet_prefix (n : Nat) (wanted : String) :
    ∃ a b : Nat → Sample, (∀ i < n, a i = b i) ∧
      ¬ witness 0 (n+1) wanted (a n) ∧ witness 0 (n+1) wanted (b n) := by
  let a := fun i => Sample.mk 0 true i true []
  let b := fun i => Sample.mk 0 true i true (if i < n then [] else [wanted])
  refine ⟨a, b, ?_, ?_, ?_⟩
  · intro i h
    simp [a, b, h]
  · simp [witness, a]
  · simp [witness, b]

end TemporalQA
