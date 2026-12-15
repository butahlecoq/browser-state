import Std

namespace Obligations

inductive Truth where
  | yes | no | missing
  deriving DecidableEq
open Truth

-- Each index denotes the same declared property at both endpoints.
structure Report (ι : Type) where
  prior : ι → Bool
  conflicts : ι → Bool
  gaps : ι → Bool

variable {ι : Type}

def report (a b : ι → Truth) : Report ι :=
  ⟨fun i => a i == yes, fun i => b i == no, fun i => b i == missing⟩

def recover (r : Report ι) (i : ι) : Truth :=
  if r.conflicts i then no else if r.gaps i then missing else yes

theorem faithful (a b : ι → Truth) (i : ι) :
    recover (report a b) i = b i := by
  cases h : b i <;> simp [recover, report, h]

theorem regression (a b : ι → Truth) (i : ι) :
    ((report a b).prior i ∧ (report a b).conflicts i) ↔
      a i = yes ∧ b i = no := by simp [report]

theorem complete (a b : ι → Truth) :
    (∀ i, (report a b).conflicts i = false ∧ (report a b).gaps i = false) ↔
      ∀ i, b i = yes := by
  apply forall_congr'
  intro i
  cases h : b i <;> simp [report, h]

-- Keeping a success for each index across samples is unsound.
example : ∃ a b : Bool → Truth, (∀ i, a i = yes ∨ b i = yes) ∧
    ¬ (∀ i, a i = yes) ∧ ¬ (∀ i, b i = yes) := by
  exact ⟨fun i => if i then yes else missing, fun i => if i then no else yes,
    by decide⟩

end Obligations
