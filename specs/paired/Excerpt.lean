import Std

namespace Excerpt

-- Offsets count original Unicode scalars, after mapping back from the
-- normalized match. `width` bounds its original length from above.
def start (size pos width budget : Nat) :=
  min (pos - (budget - width) / 2) (size - budget)

theorem covers (size pos span width budget : Nat)
    (inside : pos + span ≤ size) (bounded : span ≤ width) (fits : width ≤ budget) :
    let left := start size pos width budget
    let right := min size (left + budget)
    left ≤ pos ∧ pos + span ≤ right ∧ right - left ≤ budget := by
  simp only [start]
  omega

end Excerpt
