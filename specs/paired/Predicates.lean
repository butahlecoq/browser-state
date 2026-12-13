import Std

/- A definite result must hold in every Boolean completion of the
   observations. This models the algebra, not the DOM-to-fact adapter. -/
namespace Observed

inductive Truth where
  | yes | no | unknown
  deriving DecidableEq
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

-- An immutable gap can supply neither polarity. Every other atom is
-- conservatively allowed to reach both, regardless of its current truth.
def possible (available : Nat → Bool) : Expr → Bool → Bool
  | .atom n, _ => available n
  | .invert x, b => possible available x (!b)
  | .conj x y, true => possible available x true && possible available y true
  | .conj x y, false => possible available x false || possible available y false
  | .disj x y, true => possible available x true || possible available y true
  | .disj x y, false => possible available x false && possible available y false

def covers (t : Truth) (p : Bool → Bool) : Prop :=
  match t with
  | yes => p true = true
  | no => p false = true
  | unknown => True

theorem future_covered (available : Nat → Bool) (future : Nat → Truth)
    (fixed : ∀ i, available i = false → future i = unknown) (e : Expr) :
    covers (check future e) (possible available e) := by
  induction e with
  | atom i =>
    cases h : available i
    · simp [check, fixed i h, covers]
    · cases v : future i <;> simp [check, v, covers, possible, h]
  | invert x ih =>
    simp only [check]
    generalize check future x = a at *
    cases a <;> simp_all [covers, neg, possible]
  | conj x y left right =>
    simp only [check]
    generalize check future x = a at *
    generalize check future y = b at *
    cases a <;> cases b <;> simp_all [covers, both, possible]
  | disj x y left right =>
    simp only [check]
    generalize check future x = a at *
    generalize check future y = b at *
    cases a <;> cases b <;> simp_all [covers, either, possible]

-- Agreement on just the selected witnesses must preserve a definite
-- result even if the remaining leaves change arbitrarily.
def keeps (seen other : Nat → Truth) : Expr → Prop
  | .atom i => other i = seen i
  | .invert x => keeps seen other x
  | .conj x y =>
    if check seen x = no then keeps seen other x
    else if check seen y = no then keeps seen other y
    else keeps seen other x ∧ keeps seen other y
  | .disj x y =>
    if check seen x = yes then keeps seen other x
    else if check seen y = yes then keeps seen other y
    else keeps seen other x ∧ keeps seen other y

theorem decisive_suffices (seen other : Nat → Truth) (e : Expr)
    (known : check seen e ≠ unknown) (same : keeps seen other e) :
    check other e = check seen e := by
  induction e with
  | atom i => exact same
  | invert x ih =>
    simp only [check, keeps] at *
    generalize check seen x = a at *
    cases a <;> simp_all [neg]
  | conj x y left right =>
    simp only [check, keeps] at *
    generalize check seen x = a at *
    generalize check seen y = b at *
    cases a <;> cases b <;> simp_all [both]
      <;> cases check other x <;> rfl
  | disj x y left right =>
    simp only [check, keeps] at *
    generalize check seen x = a at *
    generalize check seen y = b at *
    cases a <;> cases b <;> simp_all [either]
      <;> cases check other x <;> rfl

end Observed
