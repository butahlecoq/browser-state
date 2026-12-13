import Std

namespace Independence

-- A pinned read has no transition. A list of explicitly requested
-- reads can share its state without changing the order of the answers.
theorem pinned {State Answer : Type} (s : State) (rs : List (State → Answer))
    (i : Nat) :
    (rs.map (fun r => r s))[i]? = rs[i]?.map (fun r => r s) := by
  simp

abbrev Inputs := Bool × Bool
def first (s : Inputs) : Inputs := (true, s.2)
def second (linked : Bool) (s : Inputs) : Inputs :=
  (if linked then false else s.1, true)

theorem commute_iff (linked : Bool) :
    (∀ s, second linked (first s) = first (second linked s)) ↔ linked = false := by
  constructor
  · intro h
    have eq := congrArg Prod.fst (h (false, false))
    cases linked <;> simp_all [first, second]
  · rintro rfl s
    rfl

-- The same initial values and distinct targets are exposed in both
-- worlds. A guard with only those inputs must abstain in both.
theorem no_uniform_approval (approve : Inputs → Bool)
    (sound : ∀ s, approve s = true → ∀ linked,
      second linked (first s) = first (second linked s)) (s : Inputs) :
    approve s = false := by
  cases h : approve s with
  | false => rfl
  | true =>
    have eq := congrArg Prod.fst (sound s h true)
    simp [first, second] at eq

end Independence
