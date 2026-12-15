import Std

/- Fix one observation pin, object and operation. Inputs are established
   candidate identities, not labels, DOM guesses or permissions. `none`
   marks an unresolved part of the scope. Combining fragments can add
   evidence and overlap, but cannot repair gaps or retract candidates. -/
namespace Association

variable {A : Type} [DecidableEq A]

inductive Summary (A : Type) where
  | few (candidate : Option A) (gap : Bool)
  | many
  deriving DecidableEq

inductive Answer (A : Type) where
  | known (candidate : Option A)
  | unknown
  | ambiguous
  deriving DecidableEq

def answer : Summary A → Answer A
  | .few a false => .known a
  | .few _ true => .unknown
  | .many => .ambiguous

def merge : Summary A → Summary A → Summary A
  | .many, _ | _, .many => .many
  | .few none g, .few a h => .few a (g || h)
  | .few a g, .few none h => .few a (g || h)
  | .few (some a) g, .few (some b) h =>
      if a = b then .few (some a) (g || h) else .many

def event : Option A → Summary A
  | none => .few none true
  | some a => .few (some a) false

def collect (xs : List (Option A)) : Summary A :=
  xs.foldr (fun x s => merge (event x) s) (.few none false)

theorem assoc (x y z : Summary A) :
    merge (merge x y) z = merge x (merge y z) := by
  cases x with
  | many => rfl
  | few a g =>
    cases y with
    | many => cases a <;> rfl
    | few b h =>
      cases z with
      | many => cases merge (.few a g) (.few b h) <;> simp [merge]
      | few c k =>
        cases a <;> cases b <;> cases c <;> simp [merge, Bool.or_assoc] <;> grind [merge]

theorem overlap (x : Summary A) : merge x x = x := by
  cases x with
  | many => rfl
  | few a g => cases a <;> simp [merge]

theorem reorder (x y : Summary A) : merge x y = merge y x := by
  cases x with
  | many => cases y <;> rfl
  | few a g =>
    cases y with
    | many => cases a <;> rfl
    | few b h =>
      cases a <;> cases b <;> simp [merge, Bool.or_comm]
      split <;> simp_all [eq_comm]

theorem partition (xs ys : List (Option A)) :
    collect (xs ++ ys) = merge (collect xs) (collect ys) := by
  induction xs with
  | nil =>
    change collect ys = merge (.few none false) (collect ys)
    cases collect ys <;> rfl
  | cons x xs ih =>
    change merge (event x) (collect (xs ++ ys)) = merge (merge (event x) (collect xs)) _
    rw [ih, assoc]

-- Exact specification independent of arrival order or multiplicity.
def Valid (xs : List (Option A)) : Summary A → Prop
  | .few a g => (none ∈ xs ↔ g = true) ∧ (∀ b, some b ∈ xs ↔ a = some b)
  | .many => ∃ a b, some a ∈ xs ∧ some b ∈ xs ∧ a ≠ b

theorem correct (xs : List (Option A)) : Valid xs (collect xs) := by
  induction xs with
  | nil => simp [collect, Valid]
  | cons x xs ih =>
    change Valid (x :: xs) (merge (event x) (collect xs))
    cases h : collect xs with
    | many =>
      rw [h] at ih
      obtain ⟨a, b, ha, hb, ne⟩ := ih
      have hm : merge (event x) .many = .many := by cases x <;> rfl
      rw [hm]
      exact ⟨a, b, List.mem_cons_of_mem _ ha, List.mem_cons_of_mem _ hb, ne⟩
    | few a g =>
      rw [h] at ih
      obtain ⟨gap, hits⟩ := ih
      cases x with
      | none => simp [event, merge, Valid, hits]
      | some x =>
        cases a with
        | none => simp [event, merge, Valid, gap, hits, eq_comm]
        | some y =>
          by_cases eq : x = y
          · subst y
            simp [event, merge, Valid, gap, hits, eq_comm]
          · simp only [event, merge, ite_eq_right eq]
            exact ⟨x, y, List.mem_cons_self, List.mem_cons_of_mem _ ((hits y).mpr rfl), eq⟩

-- Empty continuation separates all states except the unknowns.
-- One extra identity separates any two different unknowns.
theorem separate (other : ∀ a : A, ∃ b, a ≠ b) (x y : Summary A)
    (same : ∀ zs, answer (merge x (collect zs)) = answer (merge y (collect zs))) :
    x = y := by
  have zero := same []
  have unit (s : Summary A) : merge s (collect []) = s := by
    cases s with
    | many => rfl
    | few a g => cases a <;> cases g <;> rfl
  rw [unit, unit] at zero
  cases x with
  | many => cases y with
    | many => rfl
    | few b h => cases h <;> contradiction
  | few a g =>
    cases y with
    | many => cases g <;> contradiction
    | few b h =>
      cases g <;> cases h <;> simp [answer] at zero ⊢
      · exact zero
      · cases a with
        | none =>
          cases b with
          | none => rfl
          | some b =>
            obtain ⟨c, ne⟩ := other b
            simpa [collect, event, merge, answer, ne] using same [some c]
        | some a =>
          cases b with
          | none =>
            obtain ⟨c, ne⟩ := other a
            simpa [collect, event, merge, answer, ne] using same [some c]
          | some b =>
            by_cases eq : b = a
            · rw [eq]
            · simpa [collect, event, merge, answer, eq] using same [some a]

-- Any encoding that supports exact answers after every extension must
-- distinguish at least these states, regardless of its representation.
theorem minimal {Code : Type} (other : ∀ a : A, ∃ b, a ≠ b)
    (encode : List (Option A) → Code) (resume : Code → List (Option A) → Answer A)
    (exactAfter : ∀ xs zs, resume (encode xs) zs = answer (collect (xs ++ zs)))
    (xs ys : List (Option A)) (same : encode xs = encode ys) :
    collect xs = collect ys := by
  apply separate other
  intro zs
  rw [← partition, ← partition, ← exactAfter, ← exactAfter, same]

-- Every state matters, including each distinct candidate hidden by a gap.
theorem reachable (a b : A) (ne : a ≠ b) (s : Summary A) :
    ∃ xs, collect xs = s := by
  cases s with
  | many =>
    refine ⟨[some a, some b], ?_⟩
    simp [collect, merge, event, ne]
  | few c g =>
    cases c with
    | none =>
      cases g
      · exact ⟨[], rfl⟩
      · exact ⟨[none], rfl⟩
    | some x =>
      cases g
      · exact ⟨[some x], rfl⟩
      · exact ⟨[none, some x], rfl⟩

-- Before the question is known, exact answers for every key and every
-- continuation require retaining the entire key -> summary function.
-- No claim that the original page or every edge must be reconstructed.
theorem allKeys {Key Code : Type} (other : ∀ a : A, ∃ b, a ≠ b)
    (encode : (Key → List (Option A)) → Code)
    (resume : Code → Key → List (Option A) → Answer A)
    (ok : ∀ rows k zs, resume (encode rows) k zs = answer (collect (rows k ++ zs)))
    (x y : Key → List (Option A)) (same : encode x = encode y) :
    (fun k => collect (x k)) = (fun k => collect (y k)) := by
  funext k
  apply separate other
  intro zs
  rw [← partition, ← partition, ← ok, ← ok, same]

-- Same possible action IDs, exchanged object-to-action associations.
-- Even an arbitrary decoder cannot recover either binding from IDs alone.
example (decode : List Bool → Bool → Bool) :
    ¬ ∀ swap item : Bool, decode [false, true] item = (if swap then !item else item) := by
  intro ok
  have h := (ok false false).symm.trans (ok true false)
  contradiction

-- Unknown is an adequate final answer, but not a sufficient merge state.
example : answer (collect [none, some false]) = answer (collect [(none : Option Bool)]) ∧
    answer (collect [none, some false, some true]) ≠ answer (collect [none, some true]) := by
  decide

end Association
