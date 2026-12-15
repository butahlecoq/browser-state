import Std

/- A complete inventory of same-identity candidates. The compatibility
   predicate is fixed by the recording, never by the live candidate count.
   The result concerns observable material, not handler identity. -/
namespace ReplayWitness

variable {α : Type}

def resolve (compatible : α → Bool) (xs : List α) : Option α :=
  match xs.filter compatible with
  | [x] => some x
  | _ => none

theorem selected {p : α → Bool} {xs : List α} {x : α} :
    resolve p xs = some x ↔ xs.filter p = [x] := by
  unfold resolve
  cases xs.filter p with
  | nil => simp
  | cons y ys => cases ys <;> simp

-- Deleting any subset of candidates cannot switch a successful binding.
theorem deletion {p : α → Bool} {xs ys : List α} {x y : α}
    (before : resolve p xs = some x) (drop : ys.Sublist xs)
    (after : resolve p ys = some y) : y = x := by
  have h := drop.filter p
  rw [selected.mp before, selected.mp after] at h
  have m := h.subset (List.mem_singleton_self y)
  exact List.mem_singleton.mp m

-- Dropping an incompatible competitor retains the original target.
theorem keep {p : α → Bool} {x y : α} (yes : p x = true) (no : p y = false) :
    resolve p [x,y] = some x ∧ resolve p [x] = some x ∧ resolve p [y] = none := by
  simp [resolve, yes, no]

-- A singleton shortcut breaks deletion safety.
def shortcut (p : α → Bool) (xs : List α) :=
  if xs.length = 1 then xs.head? else resolve p xs

example : shortcut id [true,false] = some true ∧ shortcut id [false] = some false := by
  decide

-- Relaxing the witness can admit a new competitor. Never prefer the
-- exact match if a second candidate also satisfies the recorded witness.
example : resolve (fun _ => true) [true,false] = none := by decide

end ReplayWitness

namespace CaptureBoundary

-- Millisecond capture intervals include the start tick. Advance the
-- actual clock past the drained batch, never backdate an invalidation.
theorem ordered {prior drained start during finish : Nat}
    (batch : prior ≤ drained) (barrier : drained < start)
    (live : start ≤ during) (finished : during ≤ finish) :
    ¬ (start ≤ prior ∧ prior ≤ finish) ∧ (start ≤ during ∧ during ≤ finish) := by
  omega

end CaptureBoundary
