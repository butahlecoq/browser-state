import Std

namespace Paired

structure Profile where
  steps : Nat
  input : Nat
  output : Nat
  reasoning : Nat
  cacheRead : Nat
  toolsMs : Nat
  gapsMs : Nat
  withinMs : Nat
  outsideMs : Nat
  deriving DecidableEq

structure Run where
  passed : Bool
  wall : Nat
  tokens : Nat
  calls : Nat
  errors : Nat
  evals : Nat
  reads : Nat
  profile : Profile

structure Pair where
  task : Nat
  state : Run
  browse : Run

abbrev Metric := Run → Nat

def total (xs : List Pair) (f : Pair → Nat) := (xs.map f).sum

private theorem scale (xs : List Pair) (f : Pair → Nat) (k : Nat) :
    total xs (fun p => k * f p) = k * total xs f := by
  induction xs <;> simp_all [total, Nat.mul_add]

def gain (m : Metric) (p : Pair) := m p.browse - m p.state
def loss (m : Metric) (p : Pair) := m p.state - m p.browse

-- Use the same multiplicity on both sides of each pair.
def robust (xs : List Pair) (m : Metric) (k : Nat) : Prop :=
  ∀ w : Pair → Nat, (∀ p ∈ xs, 1 ≤ w p ∧ w p ≤ k) →
    total xs (fun p => w p * m p.state) < total xs (fun p => w p * m p.browse)

def worst (m : Metric) (k : Nat) (p : Pair) :=
  if m p.browse < m p.state then k else 1

private theorem balance (xs : List Pair) (m : Metric) (w : Pair → Nat) :
    total xs (fun p => w p * m p.state) + total xs (fun p => w p * gain m p) =
    total xs (fun p => w p * m p.browse) + total xs (fun p => w p * loss m p) := by
  induction xs with
  | nil => rfl
  | cons p ps ih =>
    have h : m p.state + gain m p = m p.browse + loss m p := by
      unfold gain loss
      omega
    have eq := congrArg (w p * ·) h
    simp only [Nat.mul_add] at eq
    simp only [total, List.map_cons, List.sum_cons] at ih ⊢
    omega

-- Exact threshold, including ties. No independence or timing model assumed.
theorem robust_iff (xs : List Pair) (m : Metric) (k : Nat) (hk : 1 ≤ k) :
    robust xs m k ↔ k * total xs (loss m) < total xs (gain m) := by
  constructor
  · intro h
    have win := h (worst m k) (by intro p _; unfold worst; split <;> omega)
    have eq := balance xs m (worst m k)
    have g : (fun p => worst m k p * gain m p) = gain m := by
      funext p
      unfold worst gain
      split
      · simp [Nat.sub_eq_zero_of_le (by omega : m p.browse ≤ m p.state)]
      · simp
    have l : (fun p => worst m k p * loss m p) = fun p => k * loss m p := by
      funext p
      unfold worst loss
      split
      · rfl
      · simp [Nat.sub_eq_zero_of_le (by omega : m p.state ≤ m p.browse)]
    rw [g, l] at eq
    rw [scale xs (loss m) k] at eq
    omega
  · intro margin w bounds
    have eq := balance xs m w
    have limits :
        total xs (gain m) ≤ total xs (fun p => w p * gain m p) ∧
        total xs (fun p => w p * loss m p) ≤ k * total xs (loss m) := by
      clear margin eq
      induction xs with
      | nil => simp [total]
      | cons p ps ih =>
        obtain ⟨lo, hi⟩ := bounds p (by simp)
        obtain ⟨g, l⟩ := ih (fun q h => bounds q (by simp [h]))
        simp only [total, List.map_cons, List.sum_cons, Nat.mul_add] at g l ⊢
        exact ⟨Nat.add_le_add (by simpa using Nat.mul_le_mul_right (gain m p) lo) g,
               Nat.add_le_add (Nat.mul_le_mul_right (loss m p) hi) l⟩
    omega

-- A candidate may change costs, but cannot trade away any baseline pass.
def preserves (xs : List Pair) : Bool :=
  xs.all fun p => !p.browse.passed || p.state.passed

def qualifies (xs : List Pair) (k : Nat) : Prop :=
  preserves xs = true ∧ robust xs Run.wall k ∧ robust xs Run.tokens k

theorem lost_pass {xs : List Pair} {p : Pair} (mem : p ∈ xs)
    (old : p.browse.passed = true) (new : p.state.passed = false) (k : Nat) :
    ¬qualifies xs k := by
  intro h
  have keep := List.all_eq_true.mp h.1 p mem
  simp [old, new] at keep

-- Executable screen for a measured or hypothetical candidate.
def screen (xs : List Pair) (k : Nat) : Bool :=
  let cheaper := fun m => decide (k * total xs (loss m) < total xs (gain m))
  preserves xs && cheaper Run.wall && cheaper Run.tokens

theorem screen_correct (xs : List Pair) (k : Nat) (hk : 1 ≤ k) :
    screen xs k = true ↔ qualifies xs k := by
  simp [screen, qualifies, robust_iff xs _ k hk, and_assoc]

-- Fixed trace stress test: charge each state call an extra cost.
def charge (xs : List Pair) (ms tok : Nat) : List Pair :=
  xs.map fun p => { p with state := { p.state with
    wall := p.state.wall + ms * p.state.calls
    tokens := p.state.tokens + tok * p.state.calls } }

def summary (xs : List Pair) (arm : Pair → Run) : List Nat :=
  [fun r => r.passed.toNat, Run.wall, Run.tokens, Run.calls, Run.errors,
    Run.evals, Run.reads].map fun m => total xs (fun p => m (arm p))

def stats (xs : List Pair) (m : Metric) : List Nat :=
  [total xs (gain m), total xs (loss m), (xs.filter fun p => m p.state < m p.browse).length]

-- A millisecond recovered on the losing side is worth k units of margin,
-- until parity. This also accounts for gains sacrificed elsewhere.
theorem repair_iff (xs ys : List Pair) (m : Metric) (k saved spent : Nat)
    (hk : 1 ≤ k)
    (recover : total ys (loss m) + saved = total xs (loss m))
    (overhead : total ys (gain m) + spent = total xs (gain m)) :
    robust ys m k ↔ k * total xs (loss m) + spent < total xs (gain m) + k * saved := by
  rw [robust_iff ys m k hk, ← recover, ← overhead, Nat.mul_add]
  omega

end Paired
