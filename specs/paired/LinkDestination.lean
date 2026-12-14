import Std

/- The list contains *all* nodes with a matching ID in the pinned
   document. Never filter hidden/ineligible duplicates before resolution. -/
namespace LinkDestination

variable {Node Text : Type}

def resolve (excerpt : Node → Option Text) : List Node → Option Text
  | [n] => excerpt n
  | _ => none

theorem source {excerpt : Node → Option Text} {nodes : List Node} {text : Text}
    (shown : resolve excerpt nodes = some text) :
    ∃ n, nodes = [n] ∧ excerpt n = some text := by
  match nodes with
  | [] => simp [resolve] at shown
  | [n] => exact ⟨n, rfl, shown⟩
  | _ :: _ :: _ => simp [resolve] at shown

theorem duplicate (excerpt : Node → Option Text) (a b : Node) (rest : List Node) :
    resolve excerpt (a :: b :: rest) = none := rfl

-- A uniquely observed target is insufficient without DOM coverage.
theorem incomplete {excerpt : Node → Option Text} {a : Node} {text : Text}
    (visible : excerpt a = some text) (missing : Node) :
    resolve excerpt [a] ≠ resolve excerpt [a, missing] := by
  simp [resolve, visible]

end LinkDestination
