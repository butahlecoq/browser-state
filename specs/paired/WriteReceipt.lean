import Std

/- A single non-idempotent request may still commit after the latest read.
   Examine even the optimistic case: each additional send commits exactly once.
   Counts refer to one operation, not total visible items in an application. -/
namespace WriteReceipt

inductive First where
  | dropped | pending | stored
  deriving DecidableEq

def now : First → Nat
  | .stored => 1
  | _ => 0

def eventual : First → Nat
  | .dropped => 0
  | _ => 1

-- An observation partitions possible histories. Rephrasing evidence
-- deterministically cannot separate histories it did not distinguish.
def Exact {α : Type} (observe : First → α) (extra : α → Nat) : Prop :=
  ∀ w, eventual w + extra (observe w) = 1

theorem must_separate {α β : Type} (observe : First → α) (render : α → β)
    (extra : β → Nat) (ok : Exact (render ∘ observe) extra)
    (x y : First) (same : observe x = observe y) : eventual x = eventual y := by
  have hx := ok x
  have hy := ok y
  simp only [Function.comp_apply, same] at hx hy
  omega

-- A common confirmation cannot settle whether the server currently has
-- the record. Independently of how an agent phrases its binary verdict.
theorem no_confirmation_oracle {α : Type} (message : First → α)
    (same : message .dropped = message .stored) (claim : α → Nat) :
    ¬ ∀ w, claim (message w) = now w := by
  intro ok
  have h := ok .dropped
  rw [same, ok .stored] at h
  contradiction

-- Even an arbitrary finite number of accurate reads can all precede commit.
theorem no_empty_read_policy {β : Type} (n : Nat) (render : List Nat → β)
    (extra : β → Nat) :
    ¬ Exact (render ∘ fun w => List.replicate n (now w)) extra := by
  intro ok
  have h := must_separate (fun w => List.replicate n (now w)) render extra ok
    .dropped .pending rfl
  contradiction

-- Stronger evidence: a terminal disposition for this exact request.
-- Feasibility in this toy model is not a permission to retry a browser action.
theorem possible_iff {α : Type} (observe : First → α) :
    (∃ extra, Exact observe extra) ↔
      ∀ x y, observe x = observe y → eventual x = eventual y := by
  constructor
  · rintro ⟨extra, ok⟩
    exact must_separate observe id extra ok
  · intro separated
    classical
    refine ⟨fun a => if a = observe .dropped then 1 else 0, ?_⟩
    intro w
    by_cases h : observe w = observe .dropped
    · rw [separated w .dropped h]
      simp [h, eventual]
    · have ne : w ≠ .dropped := fun eq => h (congrArg observe eq)
      simp only [ite_eq_right h]
      cases w <;> simp_all [eventual]

end WriteReceipt
