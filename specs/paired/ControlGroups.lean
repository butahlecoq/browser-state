import Std

/- The input is the ordered list of eligible projected fields, before
   the shared item/text budget. Grouping and flattening preserve this order.
   There is no value or enabled flag on an address. -/
namespace ControlGroups

structure Target where
  state : Nat
  owner : Nat
  action : Nat
  operation : String
  role : String
  name : String
  heading : String
  deriving DecidableEq

def cost (t : Target) : Nat :=
  t.name.utf8ByteSize + t.role.utf8ByteSize + t.heading.utf8ByteSize

def preview : List Target → Nat → Nat → List Target
  | [], _, _ => []
  | t :: ts, slots, bytes =>
    if slots = 0 ∨ bytes < cost t ∨ t.name.trimAscii.isEmpty then
      preview ts slots bytes
    else t :: preview ts (slots - 1) (bytes - cost t)

theorem bounded (ts : List Target) (slots bytes : Nat) :
    (preview ts slots bytes).length ≤ slots ∧
    ((preview ts slots bytes).map cost).sum ≤ bytes := by
  induction ts generalizing slots bytes with
  | nil => simp [preview]
  | cons t ts ih =>
    rw [preview]
    split
    · exact ih slots bytes
    · have h := ih (slots - 1) (bytes - cost t)
      simp only [List.length_cons, List.map_cons, List.sum_cons]
      omega

theorem provenance {t : Target} {ts : List Target} {slots bytes : Nat}
    (shown : t ∈ preview ts slots bytes) : t ∈ ts := by
  induction ts generalizing slots bytes with
  | nil => simp [preview] at shown
  | cons x xs ih =>
    rw [preview] at shown
    split at shown
    · exact List.mem_cons_of_mem _ (ih shown)
    · rcases List.mem_cons.mp shown with h | h
      · exact List.mem_cons.mpr (.inl h)
      · exact List.mem_cons_of_mem _ (ih h)

-- A pinned projection resolves every offered id to its own target.
-- Reusing an action number at a different state cannot satisfy this premise.
theorem sound {ts : List Target} {slots bytes pin : Nat} {t : Target}
    (resolve : Nat → Option Target)
    (projected : ∀ x ∈ ts, x.state = pin ∧ resolve x.action = some x)
    (shown : t ∈ preview ts slots bytes) :
    t.state = pin ∧ resolve t.action = some t :=
  projected t (provenance shown)

theorem stale_excluded {ts : List Target} {slots bytes pin : Nat} {t : Target}
    (resolve : Nat → Option Target)
    (projected : ∀ x ∈ ts, x.state = pin ∧ resolve x.action = some x)
    (stale : t.state ≠ pin) : t ∉ preview ts slots bytes :=
  fun shown => stale (sound resolve projected shown).1

-- A lookup for a known target may be skipped only with exact evidence.
-- An unseen target still costs a lookup, not a negative answer.
def lookups (shown needed : List Target) : Nat :=
  (needed.filter fun t => t ∉ shown).length

theorem lookup_bound (shown needed : List Target) :
    lookups shown needed ≤ needed.length := List.length_filter_le _ _

theorem missing (shown needed : List Target) (t : Target) (absent : t ∉ shown) :
    lookups shown (t :: needed) = lookups shown needed + 1 := by
  simp [lookups, absent]

theorem saved (shown needed : List Target) (t : Target) (known : t ∈ shown) :
    lookups shown (t :: needed) < (t :: needed).length := by
  have h := lookup_bound shown needed
  simp [lookups, known] at *
  omega

end ControlGroups
