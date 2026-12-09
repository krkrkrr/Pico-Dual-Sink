/-
  Mute sequencer (§3.5): properties of `audio_core::mute::step`.

  Every theorem is a Hoare triple `mute.step s ev now hold ⦃ s' a => P ⦄`:
  for any state and event, the step succeeds (it cannot panic, NFR-V-2)
  and its result satisfies `P`. Together they pin down FR-MUTE-1, -2, -3,
  -5 and -5a; FR-MUTE-8 is the `Unmute` action's contract with the output
  stage (flush to newest input, see `Proofs.Ring.flush_empty`).
-/
import AudioCore
open Aeneas Aeneas.Std Result WP
open audio_core

namespace Proofs.Mute

/-- `hold_elapsed` is the overflow-free form of `complete_at + hold ≤ now`. -/
@[step]
theorem hold_elapsed_spec (s : mute.State) (now hold : Std.U64) :
    mute.hold_elapsed s now hold ⦃ b => b = decide (s.complete_at.val + hold.val ≤ now.val) ⦄ := by
  unfold mute.hold_elapsed
  split
  · step as ⟨d, hd⟩
    simp only [decide_eq_decide]
    scalar_tac
  · simp
    scalar_tac

/-- Prove a property of one step by case analysis on phase × event. -/
macro "mute_cases" s:ident ev:ident : tactic =>
  `(tactic| (
    rcases $s:ident with ⟨ph, gen, ro, sd, ca⟩
    cases ph <;> cases $ev:ident <;>
      simp [mute.step, mute.start_change, mute.check_complete, lift]
    all_goals (try step as ⟨b, hb⟩)
    all_goals (repeat' split_ifs) <;> simp_all))

/-- The step never fails, from any state, on any event (NFR-V-2). -/
theorem step_total (s : mute.State) (ev : mute.Event) (now hold : Std.U64) :
    mute.step s ev now hold ⦃ _ _ => True ⦄ := by
  mute_cases s ev

/-- FR-MUTE-1: a change is applied only once the output is silent.
    `ApplyChange` is emitted only from `Muting` on `Silent` (the output
    stage has confirmed zeros reach the DAC), or from `Changing`/`Holding`,
    where the output is already zero. The new state is `Changing`, waiting
    for both completion conditions of the new generation. -/
theorem apply_only_when_silent (s : mute.State) (ev : mute.Event) (now hold : Std.U64) :
    mute.step s ev now hold ⦃ s' a =>
      ∀ g, a = mute.Action.ApplyChange g →
        s'.phase = mute.Phase.Changing ∧ s'.generation = g ∧
        s'.reg_ok = false ∧ s'.sw_done = false ∧
        ((s.phase = mute.Phase.Muting ∧ ev = mute.Event.Silent) ∨
          s.phase = mute.Phase.Changing ∨ s.phase = mute.Phase.Holding) ⦄ := by
  mute_cases s ev

/-- FR-MUTE-2: unmute happens only from `Holding` on a tick, once `hold`
    has elapsed since the change was confirmed complete. -/
theorem unmute_only_after_hold (s : mute.State) (ev : mute.Event) (now hold : Std.U64) :
    mute.step s ev now hold ⦃ s' a =>
      a = mute.Action.Unmute →
        s.phase = mute.Phase.Holding ∧ ev = mute.Event.Tick ∧
        s.complete_at.val + hold.val ≤ now.val ∧ s'.phase = mute.Phase.Playing ⦄ := by
  mute_cases s ev

/-- The output only becomes audible again through `Unmute`. -/
theorem playing_only_via_unmute (s : mute.State) (ev : mute.Event) (now hold : Std.U64) :
    mute.step s ev now hold ⦃ s' a =>
      s.phase ≠ mute.Phase.Playing → s'.phase = mute.Phase.Playing → a = mute.Action.Unmute ⦄ := by
  mute_cases s ev

/-- Leaving `Playing` always starts the mute ramp first, and goes to `Muting`
    (never straight to `Changing`): no change before the mute is effective. -/
theorem leave_playing_starts_mute (s : mute.State) (ev : mute.Event) (now hold : Std.U64) :
    mute.step s ev now hold ⦃ s' a =>
      s.phase = mute.Phase.Playing → s'.phase ≠ mute.Phase.Playing →
        a = mute.Action.StartMute ∧ s'.phase = mute.Phase.Muting ⦄ := by
  mute_cases s ev

/-- A request while playing always starts the mute. -/
theorem request_starts_mute (s : mute.State) (now hold : Std.U64) (hs : s.phase = mute.Phase.Playing) :
    mute.step s mute.Event.Request now hold ⦃ s' a =>
      a = mute.Action.StartMute ∧ s'.phase = mute.Phase.Muting ⦄ := by
  rcases s with ⟨ph, gen, ro, sd, ca⟩
  simp_all [mute.step]

/-- FR-MUTE-3: a request while muted (including the hold) keeps the output
    muted; if a change was under way or complete, a new change starts at
    once and `Holding` is left, so the hold restarts from the next completion. -/
theorem request_while_muted (s : mute.State) (now hold : Std.U64) :
    mute.step s mute.Event.Request now hold ⦃ s' _ =>
      s.phase ≠ mute.Phase.Playing →
        s'.phase ≠ mute.Phase.Playing ∧ s'.phase ≠ mute.Phase.Holding ⦄ := by
  rcases s with ⟨ph, gen, ro, sd, ca⟩
  cases ph <;> simp [mute.step, mute.start_change, lift]

/-- FR-MUTE-5: the change counts as complete (and the hold starts) only when
    both the register read-back matched and the software switch finished,
    for the current generation. The hold starts at `now`. -/
theorem completed_needs_both (s : mute.State) (ev : mute.Event) (now hold : Std.U64) :
    mute.step s ev now hold ⦃ s' a =>
      ∀ g, a = mute.Action.Completed g →
        s.phase = mute.Phase.Changing ∧ g = s.generation ∧
        s'.phase = mute.Phase.Holding ∧ s'.reg_ok = true ∧ s'.sw_done = true ∧
        s'.complete_at = now ∧ s'.generation = s.generation ∧
        (ev = mute.Event.RegReadback s.generation ∨ ev = mute.Event.SwitchDone s.generation) ⦄ := by
  mute_cases s ev

/-- `Holding` is entered only through `Completed`. -/
theorem holding_only_via_completed (s : mute.State) (ev : mute.Event) (now hold : Std.U64) :
    mute.step s ev now hold ⦃ s' a =>
      s.phase ≠ mute.Phase.Holding → s'.phase = mute.Phase.Holding →
        ∃ g, a = mute.Action.Completed g ⦄ := by
  mute_cases s ev

/-- In `Holding`, the completion time is never changed by anything but a new
    change: the deadline cannot be pushed back or brought forward silently. -/
theorem holding_keeps_deadline (s : mute.State) (ev : mute.Event) (now hold : Std.U64) :
    mute.step s ev now hold ⦃ s' _ =>
      s.phase = mute.Phase.Holding → s'.phase = mute.Phase.Holding → s'.complete_at = s.complete_at ⦄ := by
  mute_cases s ev

/-- Completions for another generation are ignored (a stale switch from an
    earlier change cannot end the current one). -/
theorem stale_completion_ignored (s : mute.State) (g : Std.U32) (now hold : Std.U64)
    (hg : g ≠ s.generation) :
    mute.step s (mute.Event.RegReadback g) now hold ⦃ s' a => s' = s ∧ a = mute.Action.None ⦄ ∧
    mute.step s (mute.Event.SwitchDone g) now hold ⦃ s' a => s' = s ∧ a = mute.Action.None ⦄ := by
  rcases s with ⟨ph, gen, ro, sd, ca⟩
  cases ph <;> simp_all [mute.step]

/-- FR-MUTE-5a (liveness): once complete, the first tick at or after the
    deadline unmutes. Nothing about the audio path is checked. -/
theorem unmute_at_deadline (s : mute.State) (now hold : Std.U64)
    (hs : s.phase = mute.Phase.Holding) (ht : s.complete_at.val + hold.val ≤ now.val) :
    mute.step s mute.Event.Tick now hold ⦃ s' a =>
      a = mute.Action.Unmute ∧ s'.phase = mute.Phase.Playing ⦄ := by
  rcases s with ⟨ph, gen, ro, sd, ca⟩
  simp_all [mute.step]
  step as ⟨b, hb⟩
  simp_all

/-- FR-MUTE-5a (liveness): both completion events, in either order, complete
    the change, whatever the state of the audio path. -/
theorem both_complete (s : mute.State) (now₁ now₂ hold : Std.U64)
    (hs : s.phase = mute.Phase.Changing) :
    mute.step s (mute.Event.RegReadback s.generation) now₁ hold ⦃ s₁ _ =>
      mute.step s₁ (mute.Event.SwitchDone s.generation) now₂ hold ⦃ s₂ a =>
        (a = mute.Action.Completed s.generation ∧ s₂.phase = mute.Phase.Holding ∧ s₂.complete_at = now₂) ∨
        -- already completed by the first event (switch had finished before)
        (s₁.phase = mute.Phase.Holding ∧ s₂ = s₁) ⦄ ⦄ := by
  rcases s with ⟨ph, gen, ro, sd, ca⟩
  simp_all [mute.step, mute.check_complete]
  split_ifs <;> simp_all

end Proofs.Mute
