import Lean

open Lean

structure Sample where
  seq : Int
  start : Int
  «end» : Int
  now : Int
  key : String
  generation : String
  material : Int
  activity : Int
  coverage : String
  busy : Int
  deriving FromJson, ToJson, BEq, Repr, Inhabited

structure Input extends Sample where
  kind : String
  captureStart : Int
  captureEnd : Int
  matchesCapture : Bool
  deriving FromJson, ToJson, BEq, Repr, Inhabited

structure Window where
  first : Sample
  last : Sample
  count : Int
  deriving FromJson, ToJson, BEq, Repr, Inhabited

structure State where
  deadline : Int
  quiet : Int
  maxGap : Int
  lastNow : Int
  lastEnd : Int
  lastSeq : Int
  window : Option Window
  outcome : String
  deriving FromJson, ToJson, BEq, Repr, Inhabited

structure Witness extends Window where
  closing : Option Input
  quiet : Int
  deriving FromJson, ToJson, BEq, Repr, Inhabited

structure Decision where
  outcome : String
  reason : String
  witness : Option Witness
  deriving FromJson, ToJson, BEq, Repr, Inhabited

structure Row where
  input : Input
  before : State
  after : State
  decision : Decision
  deriving FromJson, Inhabited

structure Case where
  id : Nat
  name : String
  initial : State
  rows : Array Row
  deriving FromJson, Inhabited

structure Trace where
  version : Nat
  sourceHash : String
  cases : Array Case
  deriving FromJson

def evidence (s : Sample) : Bool :=
  s.coverage == "complete" && (s.busy == 0 || s.busy == 1) &&
  !s.key.isEmpty && !s.generation.isEmpty && s.material >= 0 && s.activity >= 0

def same (a b : Sample) : Bool :=
  a.key == b.key && a.generation == b.generation &&
  a.material == b.material && a.activity == b.activity

def eligible (s : State) (w : Window) : Bool :=
  w.count >= 2 && w.last.start - w.first.end >= s.quiet

def fenceOK (s : State) (w : Window) (i : Input) : Bool :=
  s.outcome == "candidate" && same i.toSample w.last && evidence i.toSample &&
  i.busy == 0 && i.matchesCapture &&
  i.captureStart >= w.last.end && i.captureEnd >= i.captureStart &&
  i.start >= i.captureEnd && i.end >= i.start && i.now >= i.end &&
  i.captureStart - w.last.end <= s.maxGap && i.start - i.captureEnd <= s.maxGap

def finish (s : State) (outcome reason : String) (witness : Option Witness := none) :
    State × Decision :=
  ({ s with outcome }, { outcome, reason, witness })

def sampleResult (s : State) (i : Input) : State × Decision :=
  let equal := s.window.any fun w =>
    same i.toSample w.last && i.start - w.last.end <= s.maxGap
  let w := match s.window with
    | some w => if equal then { w with last := i.toSample, count := w.count + 1 }
      else { first := i.toSample, last := i.toSample, count := 1 }
    | none => { first := i.toSample, last := i.toSample, count := 1 }
  let s := { s with window := some w }
  if eligible s w then
    finish s "candidate" "sampled-quiet"
      (some { toWindow := w, closing := none, quiet := w.last.start - w.first.end })
  else finish s "pending" (if equal then "interval-short" else "new-window")

def model (s : State) (i : Input) : State × Decision :=
  if s.outcome == "deadline" then finish s "deadline" "budget"
  else if i.now < s.lastNow then
    finish { s with window := none } "unavailable" "clock-order"
  else
    let s := { s with lastNow := i.now }
    if i.now >= s.deadline then finish s "deadline" "budget"
    else if i.kind == "loss" then
      finish { s with window := none } "unavailable" "loss"
    else if i.kind == "reset" then
      finish { s with window := none, lastEnd := i.now } "pending" "reset"
    else if i.kind == "tick" then finish s "pending" "fresh-sample-required"
    else if i.kind == "fence" then
      match s.window with
      | some w =>
        if fenceOK s w i then
          finish s "settled" "capture-bound"
            (some { toWindow := w, closing := some i, quiet := w.last.start - w.first.end })
        else finish { s with window := none } "pending" "capture-fence-rejected"
      | none => finish s "pending" "capture-fence-rejected"
    else if i.kind != "sample" || i.seq <= s.lastSeq || i.start <= s.lastEnd ||
        i.end < i.start || i.now < i.end then
      finish { s with window := none } "unavailable" "sample-order"
    else
      let s := { s with lastSeq := i.seq, lastEnd := i.end }
      if !evidence i.toSample then
        finish { s with window := none } "unavailable" "required-evidence-missing"
      else if i.busy == 1 then
        finish { s with window := none } "pending" "positive-busy"
      else sampleResult s i

theorem eligible_has_samples (s : State) (w : Window) (h : eligible s w = true) :
    w.count >= 2 := by
  simp [eligible, Bool.and_eq_true] at h
  exact h.1

theorem eligible_positive_elapsed (s : State) (w : Window)
    (positive : s.quiet > 0) (h : eligible s w = true) :
    w.last.start > w.first.end := by
  simp [eligible, Bool.and_eq_true] at h
  omega

theorem fence_has_capture_order (s : State) (w : Window) (i : Input)
    (h : fenceOK s w i = true) :
    w.last.end <= i.captureStart ∧ i.captureStart <= i.captureEnd ∧
    i.captureEnd <= i.start ∧ i.start <= i.end ∧ i.end <= i.now := by
  simp [fenceOK, Bool.and_eq_true] at h
  grind

theorem fence_requires_available_idle (s : State) (w : Window) (i : Input)
    (h : fenceOK s w i = true) :
    evidence i.toSample = true ∧ i.busy = 0 ∧ i.matchesCapture = true := by
  simp [fenceOK, Bool.and_eq_true] at h
  grind

theorem fence_is_route_bound (s : State) (w : Window) (i : Input)
    (h : fenceOK s w i = true) :
    i.key = w.last.key ∧ i.generation = w.last.generation := by
  simp [fenceOK, same, Bool.and_eq_true] at h
  grind

theorem finish_preserves_deadline (s : State) (o r : String) (w : Option Witness) :
    (finish s o r w).1.deadline = s.deadline := rfl

theorem model_preserves_deadline (s : State) (i : Input) :
    (model s i).1.deadline = s.deadline := by
  unfold model
  repeat' first | split | simp_all [finish, sampleResult]

theorem sampleResult_candidate_sound (s : State) (i : Input)
    (h : (sampleResult s i).2.outcome = "candidate") :
    ∃ w, (sampleResult s i).1.window = some w ∧ eligible s w = true := by
  unfold sampleResult at *
  repeat' first | split at * | simp_all [finish, eligible]

theorem model_deadline_expires (s : State) (i : Input)
    (ordered : i.now >= s.lastNow) (expired : i.now >= s.deadline) :
    (model s i).2.outcome = "deadline" := by
  by_cases terminal : s.outcome = "deadline"
  · simp [model, finish, terminal]
  · simp [model, finish, terminal, show ¬i.now < s.lastNow by omega, expired]

theorem model_deadline_terminal (s : State) (i : Input)
    (terminal : s.outcome = "deadline") :
    (model s i).2.outcome = "deadline" := by
  simp [model, finish, terminal]

theorem model_rejects_backward_call (s : State) (i : Input)
    (active : s.outcome ≠ "deadline") (backward : i.now < s.lastNow) :
    (model s i).2.outcome = "unavailable" ∧
    (model s i).1.lastNow = s.lastNow ∧ (model s i).1.window = none := by
  simp [model, finish, active, backward]

theorem model_preserves_call_high_water (s : State) (i : Input) :
    (model s i).1.lastNow >= s.lastNow := by
  unfold model
  repeat' first | split | simp_all [finish, sampleResult] | omega

theorem fence_is_fresh (s : State) (w : Window) (i : Input)
    (h : fenceOK s w i = true) :
    i.captureStart - w.last.end <= s.maxGap ∧ i.start - i.captureEnd <= s.maxGap := by
  simp [fenceOK, Bool.and_eq_true] at h
  grind

theorem model_reset_clears_window (s : State) (i : Input)
    (active : s.outcome ≠ "deadline")
    (ordered : i.now >= s.lastNow) (beforeDeadline : i.now < s.deadline)
    (reset : i.kind = "reset") :
    (model s i).1.window = none := by
  simp [model, finish, active, show ¬i.now < s.lastNow by omega,
    show ¬i.now >= s.deadline by omega, reset]

theorem model_conditional_sample_progress (s : State) (i : Input) (w : Window)
    (window : s.window = some w) (kind : i.kind = "sample")
    (active : s.outcome ≠ "deadline")
    (ordered : i.now >= s.lastNow) (beforeDeadline : i.now < s.deadline)
    (seq : i.seq > s.lastSeq) (start : i.start > s.lastEnd)
    (interval : i.end >= i.start) (now : i.now >= i.end)
    (available : evidence i.toSample = true) (idle : i.busy = 0)
    (identity : same i.toSample w.last = true)
    (gap : i.start - w.last.end <= s.maxGap)
    (count : w.count + 1 >= 2) (quiet : i.start - w.first.end >= s.quiet) :
    (model s i).2.outcome = "candidate" := by
  simp [model, finish, sampleResult, eligible, window, kind, active,
    show ¬i.now < s.lastNow by omega, show ¬i.now >= s.deadline by omega,
    show ¬i.seq <= s.lastSeq by omega, show ¬i.start <= s.lastEnd by omega,
    show ¬i.end < i.start by omega, show ¬i.now < i.end by omega,
    available, idle, identity, gap, count, quiet]

theorem sampleResult_identity_reset (s : State) (i : Input) (w : Window)
    (window : s.window = some w) (changed : same i.toSample w.last = false) :
    (sampleResult s i).1.window =
      some { first := i.toSample, last := i.toSample, count := 1 } := by
  simp [sampleResult, window, changed, eligible, finish]

def goodInitial (s : State) : Bool :=
  s.deadline > 0 && s.quiet > 0 && s.maxGap > 0 && s.lastNow == -1 && s.lastEnd == -1 &&
  s.lastSeq == 0 && s.window.isNone && s.outcome == "pending"

def fail (message : String) : IO Unit := throw (IO.userError message)

def check (trace : Trace) (strict : Bool) : IO Unit := do
  unless trace.version == 2 && trace.sourceHash.length == 64 do fail "bad trace header"
  unless trace.cases.size == 240 do fail "missing, empty, or extra cases"
  let mut successes := 0
  let mut violations := 0
  let mut transitions := 0
  for index in [:trace.cases.size] do
    let c := trace.cases[index]!
    let expectedRows := if [1, 2, 3, 4, 17, 19].contains index then 2
      else if index == 23 then 4 else 3
    unless c.id == index && !c.name.isEmpty && goodInitial c.initial &&
        c.rows.size == expectedRows do fail s!"bad case envelope {index}"
    let mut previous := c.initial
    let mut previousNow := -1
    for rowIndex in [:c.rows.size] do
      let row := c.rows[rowIndex]!
      unless row.before == previous do fail s!"broken state chain {c.name}/{rowIndex}"
      let expected := model row.before row.input
      unless row.after == expected.1 && row.decision == expected.2 do
        fail s!"actual-JS correspondence failure {c.name}/{rowIndex}"
      unless row.after.deadline == c.initial.deadline do fail "deadline changed"
      if row.decision.outcome == "settled" then successes := successes + 1
      if strict then
        let report := fun (property : String) => do
          IO.println s!"ISSUE {property} {c.name}/{rowIndex}"
        if previous.outcome != "deadline" && row.input.now < previousNow &&
            row.after.outcome != "unavailable" then
          report "monotonic-call-time"
          violations := violations + 1
        if previous.outcome != "deadline" && row.input.now < previous.lastNow &&
            (row.after.outcome != "unavailable" || row.after.lastNow != previous.lastNow ||
             row.after.window.isSome) then
          report "monotonic-call-high-water"
          violations := violations + 1
        if previous.outcome == "deadline" && row.after.outcome != "deadline" then
          report "deadline-terminal"
          violations := violations + 1
        if row.after.outcome == "settled" then
          if let some w := row.before.window then
            if row.input.captureStart - w.last.end > row.before.maxGap ||
                row.input.start - row.input.captureEnd > row.before.maxGap then
              report "fresh-capture-fence"
              violations := violations + 1
      previous := row.after
      previousNow := row.input.now
      transitions := transitions + 1
  unless successes > 0 do fail "vacuous trace without actual settled result"
  IO.println s!"checked {trace.cases.size} cases, {transitions} actual-JS transitions, {successes} settlements"
  if violations > 0 then fail s!"{violations} policy violations"

def main (args : List String) : IO Unit := do
  let [path, mode] := args | fail "usage: Check.lean TRACE correspondence|strict"
  unless mode == "strict" || mode == "correspondence" do fail "unknown mode"
  let text ← IO.FS.readFile path
  let json ← match Json.parse text with
    | .ok x => pure x
    | .error e => throw (IO.userError s!"malformed trace: {e}")
  let trace ← match fromJson? json with
    | .ok x => pure (x : Trace)
    | .error e => throw (IO.userError s!"malformed schema: {e}")
  check trace (mode == "strict")
