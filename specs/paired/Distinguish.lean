import Std

/- A witness preserves the *existence* of observed distinctions. It does
   not preserve arbitrary answers, intent, or admissibility of actions. -/
namespace Distinguish

variable {Row Field Value : Type}

def separates (read : Row → Field → Option Value) (fields : List Field) (x y : Row) :=
  ∃ f ∈ fields, ∃ a b, read x f = some a ∧ read y f = some b ∧ a ≠ b

def covers (read : Row → Field → Option Value) (all shown : List Field) :=
  ∀ x y, separates read all x y → separates read shown x y

theorem sameDistinctions {read : Row → Field → Option Value} {all shown : List Field}
    (subset : shown.Sublist all) (ok : covers read all shown) (x y : Row) :
    separates read shown x y ↔ separates read all x y := by
  constructor
  · rintro ⟨f, member, h⟩
    exact ⟨f, subset.subset member, h⟩
  · exact ok x y

theorem missing {read : Row → Field → Option Value} {fs : List Field} {x y : Row}
    (gap : ∀ f ∈ fs, read x f = none ∨ read y f = none) :
    ¬ separates read fs x y := by
  rintro ⟨f, hf, a, b, ha, hb, _⟩
  rcases gap f hf with h | h <;> simp_all

-- Exhaustive include/exclude search; validity may also impose mandatory
-- fields. Start with a valid full representation as the upper bound.
def best (valid : List Field → Bool) (cost : List Field → Nat) :
    List Field → List Field → List Field → List Field
  | [], acc, incumbent =>
    if valid acc && decide (cost acc < cost incumbent) then acc else incumbent
  | f :: fs, acc, incumbent =>
    best valid cost fs (acc ++ [f]) (best valid cost fs acc incumbent)

theorem optimal (valid : List Field → Bool) (cost : List Field → Nat)
    (fs acc incumbent : List Field) (ok : valid incumbent = true) :
    let winner := best valid cost fs acc incumbent
    valid winner = true ∧ cost winner ≤ cost incumbent ∧
      ∀ sub, List.Sublist sub fs → valid (acc ++ sub) = true →
        cost winner ≤ cost (acc ++ sub) := by
  induction fs generalizing acc incumbent with
  | nil =>
    simp only [best]
    split
    · rename_i h
      simp at h
      exact ⟨h.1, Nat.le_of_lt h.2, by intro sub hs; cases hs; simp⟩
    · rename_i h
      refine ⟨ok, Nat.le_refl _, ?_⟩
      intro sub hs
      cases hs
      simp at h ⊢
      exact h
  | cons f fs ih =>
    have skip := ih acc incumbent ok
    have take := ih (acc ++ [f]) _ skip.1
    refine ⟨take.1, Nat.le_trans take.2.1 skip.2.1, ?_⟩
    intro sub hs hv
    cases hs with
    | cons _ rest => exact Nat.le_trans take.2.1 (skip.2.2 _ rest hv)
    | cons_cons _ rest =>
      simp only [List.append_assoc, List.singleton_append] at take
      exact take.2.2 _ rest hv

-- A unique identifier can separate every row yet omit the requested fact.
example : covers (fun r f : Bool => some (if f then r else !r)) [true,false] [true] := by
  intro x y h
  have different : x ≠ y := by
    rintro rfl
    obtain ⟨_, _, _, _, ha, hb, ne⟩ := h
    exact ne (Option.some.inj (ha.symm.trans hb))
  exact ⟨true, by simp, x, y, rfl, rfl, different⟩

end Distinguish
