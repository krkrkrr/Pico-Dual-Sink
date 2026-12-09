/-
  SPSC ring index arithmetic (`audio_core::ring`).

  Indices run modulo 2·cap. With the well-formedness condition `wf`
  (0 < cap ≤ 2^20, both indices < 2·cap, count ≤ cap):
  - nothing overflows: every function succeeds (NFR-V-2);
  - `push` never accepts more than the free space (unread data is never
    overwritten) and preserves `wf`;
  - `pop` never takes more than is buffered and preserves `wf`;
  - element k after index i is stored in slot (i + k) mod cap, so the
    consumer reads elements in the order the producer wrote them (FIFO);
  - `flush` empties the ring, so the next read is the newest data (FR-MUTE-8).
-/
import AudioCore
open Aeneas Aeneas.Std Result WP
open audio_core

namespace Proofs.Ring

/-- The abstract count: distance from `r` to `w`, modulo 2·cap. -/
def cnt (cap w r : Nat) : Nat := if r ≤ w then w - r else w + 2 * cap - r

/-- The abstract advance: `i + n`, modulo 2·cap (for i, n < 2·cap). -/
def adv (cap i n : Nat) : Nat := if 2 * cap ≤ i + n then i + n - 2 * cap else i + n

/-- Well-formed ring indices. -/
def wf (cap w r : Std.U32) : Prop :=
  0 < cap.val ∧ cap.val ≤ 2 ^ 20 ∧ w.val < 2 * cap.val ∧ r.val < 2 * cap.val ∧
  cnt cap.val w.val r.val ≤ cap.val

theorem adv_mod (cap i n : Nat) (hi : i < 2 * cap) (hn : n ≤ 2 * cap) :
    adv cap i n = (i + n) % (2 * cap) := by
  unfold adv
  split
  · rw [Nat.mod_eq_sub_mod (by omega), Nat.mod_eq_of_lt (by omega)]
  · rw [Nat.mod_eq_of_lt (by omega)]

/-- FIFO addressing: element k after index `i` lives in slot (i + k) mod cap. -/
theorem slot_of_adv (cap i k : Nat) (hi : i < 2 * cap) (hk : k ≤ 2 * cap) :
    adv cap i k % cap = (i + k) % cap := by
  rw [adv_mod cap i k hi hk, Nat.mod_mod_of_dvd _ (Dvd.intro_left 2 rfl)]

@[step]
theorem count_spec (cap w r : Std.U32) (hc : cap.val ≤ 2 ^ 20)
    (hw : w.val < 2 * cap.val) (hr : r.val < 2 * cap.val) :
    ring.count cap w r ⦃ c => c.val = cnt cap.val w.val r.val ⦄ := by
  unfold ring.count cnt
  split
  · step as ⟨c, hc'⟩
    rw [hc']; split <;> scalar_tac
  · step as ⟨d, hd⟩
    step as ⟨e, he⟩
    step as ⟨c, hc'⟩
    rw [hc', he, hd]; split <;> scalar_tac

@[step]
theorem free_spec (cap w r : Std.U32) (h : wf cap w r) :
    ring.free cap w r ⦃ f => f.val = cap.val - cnt cap.val w.val r.val ⦄ := by
  obtain ⟨_, hc, hw, hr, hk⟩ := h
  unfold ring.free
  step as ⟨c, hc'⟩
  split
  · step as ⟨f, hf⟩
    rw [hf, hc']
  · scalar_tac

@[step]
theorem advance_spec (cap i n : Std.U32) (hc : cap.val ≤ 2 ^ 20)
    (hi : i.val < 2 * cap.val) (hn : n.val ≤ 2 * cap.val) :
    ring.advance cap i n ⦃ j => j.val = adv cap.val i.val n.val ∧ j.val < 2 * cap.val ⦄ := by
  unfold ring.advance adv
  step as ⟨j, hj⟩
  step as ⟨m, hm⟩
  split
  · step as ⟨k, hk⟩
    split <;> scalar_tac
  · simp only [spec_ok]
    split <;> scalar_tac

@[step]
theorem slot_spec (cap i : Std.U32) (hi : i.val < 2 * cap.val) :
    ring.slot cap i ⦃ k => k.val = i.val % cap.val ∧ k.val < cap.val ⦄ := by
  unfold ring.slot
  split
  · step as ⟨k, hk⟩
    refine ⟨?_, by scalar_tac⟩
    rw [hk, show i.val = (i.val - cap.val) + cap.val by scalar_tac, Nat.add_mod_right,
      Nat.mod_eq_of_lt (by scalar_tac)]
    scalar_tac
  · simp only [spec_ok]
    exact ⟨(Nat.mod_eq_of_lt (by scalar_tac)).symm, by scalar_tac⟩

theorem cnt_le (cap w r : Nat) (hw : w < 2 * cap) (hr : r < 2 * cap) : cnt cap w r < 2 * cap := by
  unfold cnt; split <;> omega

/-- Count after moving the write index by `a`, if `a` fits in the free space. -/
theorem cnt_after_write (cap w r a : Nat) (hw : w < 2 * cap) (hr : r < 2 * cap)
    (hk : cnt cap w r ≤ cap) (ha : a ≤ cap - cnt cap w r) :
    cnt cap (adv cap w a) r = cnt cap w r + a := by
  unfold cnt adv at *
  split_ifs at * <;> omega

/-- Count after moving the read index by `t`, if `t` is at most the count. -/
theorem cnt_after_read (cap w r t : Nat) (hw : w < 2 * cap) (hr : r < 2 * cap)
    (ht : t ≤ cnt cap w r) :
    cnt cap w (adv cap r t) = cnt cap w r - t := by
  unfold cnt adv at *
  split_ifs at * <;> omega

/-- `push` accepts `min n free`, rejects the rest, and keeps the ring
    well-formed: unread data is never overwritten. -/
theorem push_spec (cap w r n : Std.U32) (h : wf cap w r) :
    ring.push cap w r n ⦃ p =>
      p.accepted.val = min n.val (cap.val - cnt cap.val w.val r.val) ∧
      p.accepted.val + p.rejected.val = n.val ∧
      p.w.val = adv cap.val w.val p.accepted.val ∧
      cnt cap.val p.w.val r.val = cnt cap.val w.val r.val + p.accepted.val ∧
      wf cap p.w r ⦄ := by
  have h' := h
  obtain ⟨h0, hc, hw, hr, hk⟩ := h'
  unfold ring.push
  step as ⟨f, hf⟩
  let a := if n ≤ f then n else f
  have hacc : a.val = min n.val (cap.val - cnt cap.val w.val r.val) := by
    simp only [a]; split <;> scalar_tac
  have hle : a.val ≤ cap.val - cnt cap.val w.val r.val := by rw [hacc]; exact Nat.min_le_right _ _
  have e : (if n ≤ f then ok n else ok f : Result Std.U32) = ok a := by simp only [a]; split <;> rfl
  rw [e, bind_ok]
  step as ⟨rej, hrej⟩
  step as ⟨w', hw', hw'lt⟩
  have hca := cnt_after_write cap.val w.val r.val a.val hw hr hk hle
  refine ⟨hacc, by scalar_tac, hw', by rw [hw']; exact hca, h0, hc, hw'lt, hr, ?_⟩
  rw [hw', hca]
  scalar_tac

/-- `pop` takes `min n count`, reports the rest as missing (underrun), and
    keeps the ring well-formed. -/
theorem pop_spec (cap w r n : Std.U32) (h : wf cap w r) :
    ring.pop cap w r n ⦃ p =>
      p.taken.val = min n.val (cnt cap.val w.val r.val) ∧
      p.taken.val + p.missing.val = n.val ∧
      p.r.val = adv cap.val r.val p.taken.val ∧
      cnt cap.val w.val p.r.val = cnt cap.val w.val r.val - p.taken.val ∧
      wf cap w p.r ⦄ := by
  have h' := h
  obtain ⟨h0, hc, hw, hr, hk⟩ := h'
  unfold ring.pop
  step as ⟨c, hcnt⟩
  let t := if n ≤ c then n else c
  have htk : t.val = min n.val (cnt cap.val w.val r.val) := by
    simp only [t]; split <;> scalar_tac
  have hle : t.val ≤ cnt cap.val w.val r.val := by rw [htk]; exact Nat.min_le_right _ _
  have e : (if n ≤ c then ok n else ok c : Result Std.U32) = ok t := by simp only [t]; split <;> rfl
  rw [e, bind_ok]
  step as ⟨mis, hmis⟩
  step as ⟨r', hr', hr'lt⟩
  have hcr := cnt_after_read cap.val w.val r.val t.val hw hr hle
  refine ⟨htk, by scalar_tac, hr', by rw [hr']; exact hcr, h0, hc, hw, hr'lt, ?_⟩
  rw [hr', hcr]
  scalar_tac

/-- FR-MUTE-8: after `flush`, nothing stale is left to read. -/
theorem flush_empty (cap w : Std.U32) :
    ring.flush w ⦃ r => cnt cap.val w.val r.val = 0 ⦄ := by
  unfold ring.flush cnt
  simp

end Proofs.Ring
