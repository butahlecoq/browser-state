import Std

/- A finite ordered grant, one owner. Tokens identify individual sends,
   not controls. A material key includes the physical binding, epochs,
   operation and arguments. Only a unique resolution supplies a key. -/
namespace SafeStop

structure Permit where
  token : Nat
  material : Nat
  deadline : Nat
  requireHistory : Bool

inductive Truth where
  | yes | no | unknown
  deriving DecidableEq

structure Check where
  material : Option Nat
  tick : Nat
  fresh : Bool
  current : Truth
  conflict : Bool
  gap : Bool

-- Recheck this at the send boundary, not just during preparation.
def allowed (p : Permit) (c : Check) : Bool :=
  c.material == some p.material && c.tick < p.deadline && c.fresh &&
    c.current == .yes && (!p.requireHistory || (!c.conflict && !c.gap))

theorem requirements (p : Permit) (c : Check) :
    allowed p c ↔ c.material = some p.material ∧ c.tick < p.deadline ∧
      c.fresh ∧ c.current = .yes ∧
      (p.requireHistory → c.conflict = false ∧ c.gap = false) := by
  cases h : p.requireHistory <;> simp [allowed, h, and_assoc]

inductive Dispatch where
  | acknowledged | rejected | unknown
  deriving DecidableEq

-- A missing/lost reply is unknown. A postcondition is a separate
-- observation, not inferred from dispatch. Both are scoped to this token.
structure Attempt where
  check : Check
  replyFor : Option Nat
  dispatch : Dispatch
  effect : Truth
  timelyFresh : Bool

inductive Decision where
  | before | after | advance
  deriving DecidableEq

def decideStep (p : Permit) (a : Attempt) : Decision :=
  if !allowed p a.check then .before
  else if a.replyFor == some p.token && a.dispatch == .acknowledged &&
      a.timelyFresh && a.effect == .yes then .advance
  else .after

theorem advance_iff (p : Permit) (a : Attempt) :
    decideStep p a = .advance ↔ allowed p a.check ∧ a.replyFor = some p.token ∧
      a.dispatch = .acknowledged ∧ a.timelyFresh ∧ a.effect = .yes := by
  cases h : allowed p a.check <;> simp [decideStep, h, and_assoc]

inductive Stop where
  | exhausted | preSend | postSend
  deriving DecidableEq

structure Trace where
  sent : List Nat
  stop : Stop

-- The stream is a specification of possible observations. The post-send
-- fields are relevant only when this step consumed its permission.
def run : List Permit → List Attempt → Trace
  | [], _ => ⟨[], .exhausted⟩
  | _ :: _, [] => ⟨[], .preSend⟩
  | p :: ps, a :: rest =>
    match decideStep p a with
    | .before => ⟨[], .preSend⟩
    | .after => ⟨[p.token], .postSend⟩
    | .advance =>
      let r := run ps rest
      ⟨p.token :: r.sent, r.stop⟩

theorem sent_prefix (ps : List Permit) (xs : List Attempt) :
    (run ps xs).sent <+: ps.map Permit.token := by
  induction ps generalizing xs with
  | nil => simp [run]
  | cons p ps ih =>
    cases xs with
    | nil => simp [run]
    | cons a xs =>
      cases h : decideStep p a <;> simp [run, h, ih xs]

theorem once (ps : List Permit) (xs : List Attempt)
    (unique : (ps.map Permit.token).Nodup) : (run ps xs).sent.Nodup :=
  unique.sublist (sent_prefix ps xs).sublist

theorem bounded (ps : List Permit) (xs : List Attempt) :
    (run ps xs).sent.length ≤ ps.length := by
  simpa using (sent_prefix ps xs).length_le

-- Exhaustion requires every permitted step to advance. Merely sending
-- every command (e.g. losing the final reply) does not suffice.
def allVerified : List Permit → List Attempt → Prop
  | [], _ => True
  | _ :: _, [] => False
  | p :: ps, a :: xs =>
    allowed p a.check ∧ a.replyFor = some p.token ∧ a.dispatch = .acknowledged ∧
      a.timelyFresh ∧ a.effect = .yes ∧ allVerified ps xs

theorem exhausted_iff (ps : List Permit) (xs : List Attempt) :
    (run ps xs).stop = .exhausted ↔ allVerified ps xs := by
  induction ps generalizing xs with
  | nil => simp [run, allVerified]
  | cons p ps ih =>
    cases xs with
    | nil => simp [run, allVerified]
    | cons a xs =>
      have step : allVerified (p :: ps) (a :: xs) ↔
          decideStep p a = .advance ∧ allVerified ps xs := by
        simp [allVerified, advance_iff, and_assoc]
      rw [step]
      cases h : decideStep p a <;> simp [run, h, ih]

-- Any number of successful steps, then the first stop. Neither the
-- remaining permissions nor any better later evidence can undo that stop.
theorem first_stop (steps : List (Permit × Attempt))
    (ok : ∀ s ∈ steps, decideStep s.1 s.2 = .advance)
    (p : Permit) (a : Attempt) (tail : List Permit) (later : List Attempt)
    (halt : decideStep p a ≠ .advance) :
    run (steps.map Prod.fst ++ p :: tail) (steps.map Prod.snd ++ a :: later) =
      if allowed p a.check then ⟨steps.map (fun s => s.1.token) ++ [p.token], .postSend⟩
      else ⟨steps.map (fun s => s.1.token), .preSend⟩ := by
  induction steps with
  | nil =>
    cases h : allowed p a.check <;> simp [run, decideStep, h] at halt ⊢
    rw [ite_eq_right (fun ⟨⟨⟨r,d⟩,t⟩,e⟩ => halt r d t e)]
  | cons step steps ih =>
    rw [List.forall_mem_cons] at ok
    cases h : allowed p a.check <;> simp [run, ok.1, ih ok.2, h]

theorem lost_reply (p : Permit) (a : Attempt) (tail : List Permit) (later : List Attempt)
    (ready : allowed p a.check) (lost : a.dispatch = .unknown) :
    run (p :: tail) (a :: later) = ⟨[p.token], .postSend⟩ := by
  simp [run, decideStep, ready, lost]

-- Non-vacuity and a counterexample to admitting a repaired current value
-- when the caller required every sampled value to match.
private def grant : Permit := ⟨7, 42, 10, true⟩
private def good : Attempt := ⟨⟨some 42, 9, true, .yes, false, false⟩,
  some 7, .acknowledged, .yes, true⟩

example : (run [grant] [good]).stop = .exhausted := by decide
example : decideStep grant {good with check := {good.check with gap := true}} = .before ∧
    decideStep {grant with requireHistory := false}
      {good with check := {good.check with gap := true}} = .advance := by decide

end SafeStop
