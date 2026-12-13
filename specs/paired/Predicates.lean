import Std

/- A definite result must hold in every Boolean completion of the
   observations. This models the algebra, not the DOM-to-fact adapter. -/
namespace Observed

inductive Truth where
  | yes | no | unknown
open Truth

def agrees : Truth → Bool → Prop
  | yes, b => b = true
  | no, b => b = false
  | unknown, _ => True

def neg : Truth → Truth
  | yes => no
  | no => yes
  | unknown => unknown

def both : Truth → Truth → Truth
  | no, _ | _, no => no
  | yes, yes => yes
  | _, _ => unknown

def either : Truth → Truth → Truth
  | yes, _ | _, yes => yes
  | no, no => no
  | _, _ => unknown

inductive Expr where
  | atom (id : Nat)
  | invert (x : Expr)
  | conj (x y : Expr)
  | disj (x y : Expr)

def check (seen : Nat → Truth) : Expr → Truth
  | .atom n => seen n
  | .invert x => neg (check seen x)
  | .conj x y => both (check seen x) (check seen y)
  | .disj x y => either (check seen x) (check seen y)

def eval (world : Nat → Bool) : Expr → Bool
  | .atom n => world n
  | .invert x => !(eval world x)
  | .conj x y => eval world x && eval world y
  | .disj x y => eval world x || eval world y

theorem sound (seen : Nat → Truth) (world : Nat → Bool)
    (consistent : ∀ i, agrees (seen i) (world i)) (e : Expr) :
    agrees (check seen e) (eval world e) := by
  induction e with
  | atom i => exact consistent i
  | invert x ih =>
    simp only [check, eval]
    generalize check seen x = a at *
    cases a <;> simp_all [agrees, neg]
  | conj x y left right =>
    simp only [check, eval]
    generalize check seen x = a at *
    generalize check seen y = b at *
    cases a <;> cases b <;> simp_all [agrees, both]
  | disj x y left right =>
    simp only [check, eval]
    generalize check seen x = a at *
    generalize check seen y = b at *
    cases a <;> cases b <;> simp_all [agrees, either]

def threshold (known n : Nat) (exhaustive : Bool) : Truth :=
  if n ≤ known then yes else if exhaustive then no else unknown

theorem threshold_sound (known actual n : Nat) (exhaustive : Bool)
    (lower : known ≤ actual) (exactCount : exhaustive = true → known = actual) :
    agrees (threshold known n exhaustive) (decide (n ≤ actual)) := by
  unfold threshold
  split
  · simp [agrees, Nat.le_trans ‹n ≤ known› lower]
  · split
    · have h := exactCount (by assumption)
      simp [agrees]
      omega
    · trivial

end Observed
