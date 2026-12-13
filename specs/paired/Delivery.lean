import Std

/- A page is a map to optional sections. `none` is genuine absence;
   it never instructs the receiver to reuse a previously shown field. -/
namespace Delivery

variable {Key Section : Type} [DecidableEq Section]

abbrev Page (K V : Type) := K → Option V

def reuse (allowed : Key → Bool) (prior next : Page Key Section) (k : Key) : Bool :=
  allowed k && (prior k).isSome && decide (prior k = next k)

def reconstruct (allowed : Key → Bool) (prior held next : Page Key Section) :
    Page Key Section :=
  fun k => if reuse allowed prior next k then held k else next k

theorem exact_view (allowed : Key → Bool) (prior held next : Page Key Section)
    (ack : ∀ k, allowed k = true → held k = prior k) :
    reconstruct allowed prior held next = next := by
  funext k
  unfold reconstruct
  split
  · rename_i h
    simp [reuse] at h
    exact (ack k h.1.1).trans h.2
  · rfl

theorem checkpoint (prior held next : Page Key Section) :
    reconstruct (fun _ => false) prior held next = next := by
  apply exact_view
  simp

-- A common observation number alone cannot certify which view was sent.
example : reconstruct (fun _ : Unit => true) (fun _ => some 1)
    (fun _ => some 2) (fun _ => some 1) () ≠ some 1 := by decide

end Delivery
