/-
  Sample conversion and gain (`audio_core::convert`).

  - NFR-Q-1 (bit-perfect): a 16- or 24-bit USB sample, put into a 32-bit
    I2S slot, passed through the gain stage at unity, and read back out of
    the slot, gives exactly the original bytes.
  - The gain functions never fail (no overflow, NFR-V-2) and never amplify.
-/
import AudioCore
open Aeneas Aeneas.Std Result WP
open audio_core

namespace Proofs.Convert

@[step]
theorem unity_spec : convert.UNITY ⦃ u => u.val = 65536 ⦄ := by
  unfold convert.UNITY
  step as ⟨u, hu⟩
  rw [hu]
  simp [U32.size, U32.numBits]

@[step]
theorem s16le_to_slot_spec (b0 b1 : Std.U8) :
    convert.s16le_to_slot b0 b1 ⦃ s =>
      s.bv = (b1.bv.zeroExtend 32 <<< 24) ||| (b0.bv.zeroExtend 32 <<< 16) ⦄ := by
  unfold convert.s16le_to_slot
  step*

@[step]
theorem slot_to_s16le_spec (s : Std.I32) :
    convert.slot_to_s16le s ⦃ p =>
      p.1.bv = (s.bv >>> 16).truncate 8 ∧ p.2.bv = (s.bv >>> 24).truncate 8 ⦄ := by
  unfold convert.slot_to_s16le
  step*
  simp only [i2_post, i5_post, UScalar.cast_bv_eq, i1_post1, i4_post1, i_post1, i3_post1, v_post,
    IScalar.hcast_bv_eq]
  constructor <;> bv_tac 32

/-- At unity gain or above, the gain stage is the identity (bit-perfect path). -/
@[step]
theorem apply_gain_unity (s : Std.I32) (g : Std.U32) (hg : 65536 ≤ g.val) :
    convert.apply_gain s g ⦃ o => o = s ⦄ := by
  unfold convert.apply_gain
  step as ⟨u, hu⟩
  split
  · simp
  · scalar_tac

@[step]
theorem s24le_to_slot_spec (b0 b1 b2 : Std.U8) :
    convert.s24le_to_slot b0 b1 b2 ⦃ s =>
      s.bv = (b2.bv.zeroExtend 32 <<< 24) ||| (b1.bv.zeroExtend 32 <<< 16) |||
        (b0.bv.zeroExtend 32 <<< 8) ⦄ := by
  unfold convert.s24le_to_slot
  step*

@[step]
theorem slot_to_s24le_spec (s : Std.I32) :
    convert.slot_to_s24le s ⦃ p =>
      p.1.bv = (s.bv >>> 8).truncate 8 ∧ p.2.1.bv = (s.bv >>> 16).truncate 8 ∧
      p.2.2.bv = (s.bv >>> 24).truncate 8 ⦄ := by
  unfold convert.slot_to_s24le
  step*
  simp only [i2_post, i5_post, i8_post, UScalar.cast_bv_eq, i1_post1, i4_post1, i7_post1, i_post1,
    i3_post1, i6_post1, v_post, IScalar.hcast_bv_eq]
  refine ⟨?_, ?_, ?_⟩ <;> bv_tac 32

/-- NFR-Q-1, 16-bit: USB bytes → slot → unity gain → slot bytes is the identity. -/
theorem bit_perfect_16 (b0 b1 : Std.U8) (g : Std.U32) (hg : 65536 ≤ g.val) :
    convert.s16le_to_slot b0 b1 ⦃ s =>
      convert.apply_gain s g ⦃ o =>
        convert.slot_to_s16le o ⦃ p => p = (b0, b1) ⦄ ⦄ ⦄ := by
  step as ⟨s, hs⟩
  step as ⟨o, ho⟩
  subst ho
  step as ⟨p, h0, h1⟩
  rcases p with ⟨c0, c1⟩
  simp only at h0 h1
  simp only [Prod.mk.injEq]
  rw [hs] at h0 h1
  constructor
  · apply U8.bv_eq_imp_eq; simp only [h0]; bv_decide
  · apply U8.bv_eq_imp_eq; simp only [h1]; bv_decide

/-- NFR-Q-1, 24-bit: USB bytes → slot → unity gain → slot bytes is the identity. -/
theorem bit_perfect_24 (b0 b1 b2 : Std.U8) (g : Std.U32) (hg : 65536 ≤ g.val) :
    convert.s24le_to_slot b0 b1 b2 ⦃ s =>
      convert.apply_gain s g ⦃ o =>
        convert.slot_to_s24le o ⦃ p => p = (b0, b1, b2) ⦄ ⦄ ⦄ := by
  step as ⟨s, hs⟩
  step as ⟨o, ho⟩
  subst ho
  step as ⟨p, h0, h1, h2⟩
  rcases p with ⟨c0, c1, c2⟩
  simp only at h0 h1 h2
  simp only [Prod.mk.injEq]
  rw [hs] at h0 h1 h2
  refine ⟨?_, ?_, ?_⟩
  · apply U8.bv_eq_imp_eq; simp only [h0]; bv_decide
  · apply U8.bv_eq_imp_eq; simp only [h1]; bv_decide
  · apply U8.bv_eq_imp_eq; simp only [h2]; bv_decide

/-- Bound on the gain product below unity: |s·g| ≤ 2^31·2^16. -/
theorem gain_product_bound (s g : Int) (hs1 : -2 ^ 31 ≤ s) (hs2 : s < 2 ^ 31)
    (hg1 : 0 ≤ g) (hg2 : g < 65536) :
    -(2 ^ 31 * 65536) ≤ s * g ∧ s * g ≤ 2 ^ 31 * 65536 := by
  constructor
  · rcases le_or_gt 0 s with h | h
    · have : 0 ≤ s * g := Int.mul_nonneg h hg1
      scalar_tac
    · have : -2 ^ 31 * g ≤ s * g := Int.mul_le_mul_of_nonneg_right hs1 hg1
      have : -(2 ^ 31 * 65536) ≤ -2 ^ 31 * g := by scalar_tac +nonLin
      scalar_tac
  · rcases le_or_gt 0 s with h | h
    · have : s * g ≤ 2 ^ 31 * g := Int.mul_le_mul_of_nonneg_right (by scalar_tac) hg1
      have : 2 ^ 31 * g ≤ 2 ^ 31 * 65536 := by scalar_tac +nonLin
      scalar_tac
    · have : s * g ≤ 0 := Int.mul_nonpos_of_nonpos_of_nonneg (by scalar_tac) hg1
      scalar_tac

/-- The gain stage never fails, for any sample and any gain (NFR-V-2):
    below unity the product |s|·g < 2^31·2^16 fits in i64. -/
@[step]
theorem apply_gain_total (s : Std.I32) (g : Std.U32) :
    convert.apply_gain s g ⦃ _ => True ⦄ := by
  unfold convert.apply_gain
  step as ⟨u, hu⟩
  split
  · simp
  · rename_i hg
    have hg' : g.val < 65536 := by scalar_tac
    step with IScalar.cast_inBounds_spec as ⟨a, ha⟩
    step with UScalar.hcast_inBounds_spec as ⟨b, hb⟩
    have hbd := gain_product_bound s.val g.val (by scalar_tac) (by scalar_tac) (by scalar_tac)
      (by scalar_tac)
    step as ⟨p, hp⟩
    step*

/-- Combined gains never fail. -/
@[step]
theorem mul_gain_total (a b : Std.U32) : convert.mul_gain a b ⦃ _ => True ⦄ := by
  unfold convert.mul_gain
  step as ⟨u, hu⟩
  have e1 : (if a > u then ok u else ok a : Result Std.U32) = ok (if a > u then u else a) := by
    split <;> rfl
  have e2 : (if b > u then ok u else ok b : Result Std.U32) = ok (if b > u then u else b) := by
    split <;> rfl
  rw [e1, bind_ok, e2, bind_ok]
  have ha : (if a > u then u else a).val ≤ 65536 := by split <;> scalar_tac
  have hb : (if b > u then u else b).val ≤ 65536 := by split <;> scalar_tac
  step*

/-- Ramp gains never fail. -/
@[step]
theorem ramp_gain_total (pos len : Std.U32) : convert.ramp_gain pos len ⦃ _ => True ⦄ := by
  unfold convert.ramp_gain
  step*

end Proofs.Convert
