import Std

namespace SelectArguments

structure Domain where
  state : Nat
  action : Nat
  pairs : List (String × String)
  contextBytes : Nat

def cost (d : Domain) : Nat :=
  d.contextBytes + (d.pairs.map fun p => p.1.utf8ByteSize + p.2.utf8ByteSize).sum

-- Eligible domains in delivery order, including compact controls first.
def offer : List Domain → Nat → Nat → List Domain
  | [], _, _ => []
  | d :: ds, slots, bytes =>
    if d.pairs.isEmpty ∨ slots < d.pairs.length ∨ bytes < cost d then
      offer ds slots bytes
    else d :: offer ds (slots - d.pairs.length) (bytes - cost d)

theorem bounded (ds : List Domain) (slots bytes : Nat) :
    ((offer ds slots bytes).map fun d => d.pairs.length).sum ≤ slots ∧
    ((offer ds slots bytes).map cost).sum ≤ bytes := by
  induction ds generalizing slots bytes with
  | nil => simp [offer]
  | cons d ds ih =>
    rw [offer]
    split
    · exact ih slots bytes
    · have h := ih (slots - d.pairs.length) (bytes - cost d)
      simp only [List.map_cons, List.sum_cons]
      omega

-- The entire list, including duplicate values and ordering, comes from
-- that action at that pin. No uniqueness or enabledness is assumed.
theorem binding {ds : List Domain} {d : Domain} {slots bytes pin : Nat}
    (resolve : Nat → Option (List (String × String)))
    (projected : ∀ x ∈ ds, x.state = pin ∧ resolve x.action = some x.pairs)
    (shown : d ∈ offer ds slots bytes) :
    d.state = pin ∧ resolve d.action = some d.pairs := by
  apply projected
  clear projected
  induction ds generalizing slots bytes with
  | nil => simp [offer] at shown
  | cons x xs ih =>
    rw [offer] at shown
    split at shown
    · exact List.mem_cons_of_mem _ (ih shown)
    · rcases List.mem_cons.mp shown with h | h
      · exact List.mem_cons.mpr (.inl h)
      · exact List.mem_cons_of_mem _ (ih h)

end SelectArguments
