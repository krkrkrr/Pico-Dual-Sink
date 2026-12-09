/-
  CRC-32 for the checksum tap (FR-OBS-A3, T12): the loops terminate and
  never fail, for any input (NFR-V-2). Agreement with zlib's CRC-32 is
  checked by the host tests (`crates/audio-core/src/crc.rs`).
-/
import AudioCore
open Aeneas Aeneas.Std Result WP
open audio_core

namespace Proofs.Crc

@[step]
theorem update_byte_loop_total (c k : Std.U32) (hk : k.val ≤ 8) :
    crc.update_byte_loop c k ⦃ _ => True ⦄ := by
  unfold crc.update_byte_loop
  apply loop.spec_decr_nat (fun (x : Std.U32 × Std.U32) => 8 - x.2.val)
    (fun x => x.2.val ≤ 8) (fun _ => True)
  · rintro ⟨c, k⟩ hk
    simp only at hk ⊢
    unfold crc.update_byte_loop.body
    by_cases hk8 : k < 8#u32
    · simp only [hk8, ite_true]
      step as ⟨i, _, _⟩
      by_cases h : i = 1#u32
      · simp only [h, ite_true]
        step*
      · simp only [h, ite_false]
        step*
    · simp [hk8]
  · exact hk

@[step]
theorem update_byte_total (reg : Std.U32) (b : Std.U8) :
    crc.update_byte reg b ⦃ _ => True ⦄ := by
  unfold crc.update_byte
  step*

@[step]
theorem update_loop_total (data : Slice Std.U8) (c : Std.U32) (i : Std.Usize)
    (hi : i.val ≤ data.length) :
    crc.update_loop data c i ⦃ _ => True ⦄ := by
  unfold crc.update_loop
  apply loop.spec_decr_nat (fun (x : Std.U32 × Std.Usize) => data.length - x.2.val)
    (fun x => x.2.val ≤ data.length) (fun _ => True)
  · rintro ⟨c, i⟩ hi
    simp only at hi
    unfold crc.update_loop.body
    split
    · step*
  · exact hi

/-- CRC-32 of any buffer is computed without failure (NFR-V-2). -/
theorem crc32_total (data : Slice Std.U8) : crc.crc32 data ⦃ _ => True ⦄ := by
  unfold crc.crc32 crc.update
  step*

end Proofs.Crc
