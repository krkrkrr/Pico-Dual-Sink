/-
  Input selector (§3.3) and its composition with the mute sequencer.

  `want` below is the specification of the three policies, written
  directly in Lean; `decide_spec` proves the Rust `decide` implements it.
  The step is proved through its three parts: `record` (activity),
  `manual` (button/command) and `auto` (policy, unless locked).
-/
import AudioCore
import Proofs.Mute
open Aeneas Aeneas.Std Result WP
open audio_core

namespace Proofs.Select

deriving instance DecidableEq for select.Source

/-- The derived `PartialEq` on `Source` is equality. -/
@[simp]
theorem source_eq (a b : select.Source) :
    select.Source.Insts.CoreCmpPartialEqSource.eq a b = ok (decide (a = b)) := by
  cases a <;> cases b <;>
    simp [select.Source.Insts.CoreCmpPartialEqSource.eq, select.Source.read_discriminant]

/-- `saturating_add` on u64 is `min (x + y) U64.max`. -/
@[simp]
theorem u64_saturating_add_val (x y : Std.U64) :
    (core.num.U64.saturating_add x y).val = min (x.val + y.val) U64.max := by
  simp only [core.num.U64.saturating_add, UScalar.saturating_add, UScalar.val, BitVec.toNat_ofNat]
  have hb : UScalar.max UScalarTy.U64 < 2 ^ UScalarTy.U64.numBits := by
    simp [UScalar.max_def, UScalarTy.numBits]
  rw [Nat.mod_eq_of_lt (lt_of_le_of_lt (min_le_left _ _) hb), min_comm]
  simp [UScalar.max_def, U64.max_def, U64.numBits, UScalarTy.numBits]

/-- Specification of the policies (FR-SEL-2, FR-SEL-3).
    - `UsbFirst` / `BtFirst`: the preferred input if active, else the other, else none.
    - `LastWins` (default): of the active inputs, the one that started last;
      on a tie, keep the current choice if it is one of them. -/
def want (s : select.State) : select.Source :=
  match s.policy with
  | .UsbFirst => if s.usb_active then .Usb else if s.bt_active then .Bt else .None
  | .BtFirst => if s.bt_active then .Bt else if s.usb_active then .Usb else .None
  | .LastWins =>
    if s.usb_active ∧ s.bt_active then
      if s.usb_since.val > s.bt_since.val then .Usb
      else if s.bt_since.val > s.usb_since.val then .Bt
      else if s.selected = .Bt then .Bt else .Usb
    else if s.usb_active then .Usb
    else if s.bt_active then .Bt
    else .None

@[step]
theorem decide_spec (s : select.State) : select.decide s ⦃ d => d = want s ⦄ := by
  rcases s with ⟨sel, pol, ua, ba, us, bs, mu⟩
  cases pol <;> simp [select.decide, want] <;> (repeat' split_ifs) <;> simp_all

/-- The policy never picks an inactive input (FR-SEL-1: the output is one
    active source, or none). -/
theorem want_active (s : select.State) :
    (want s = .Usb → s.usb_active) ∧ (want s = .Bt → s.bt_active) := by
  rcases s with ⟨sel, pol, ua, ba, us, bs, mu⟩
  cases pol <;> simp [want] <;> (repeat' split_ifs) <;> simp_all

/-- If some input is active, the policy picks one (no needless silence). -/
theorem want_some (s : select.State) (h : s.usb_active ∨ s.bt_active) : want s ≠ .None := by
  rcases s with ⟨sel, pol, ua, ba, us, bs, mu⟩
  cases pol <;> simp [want] <;> (repeat' split_ifs) <;> simp_all

/-- FR-SEL-2 (default policy): an input that starts while the other is
    playing takes over: it started last. -/
theorem last_wins_newcomer (s : select.State) (h : s.policy = .LastWins)
    (hu : s.usb_active) (hb : s.bt_active) (ht : s.usb_since.val < s.bt_since.val) :
    want s = .Bt := by
  rcases s with ⟨sel, pol, ua, ba, us, bs, mu⟩
  simp only at h hu hb ht
  simp only [want, h, hu, hb, and_self, ite_true, gt_iff_lt]
  have : ¬ bs.val < us.val := by scalar_tac
  simp [this, ht]

@[step]
theorem record_spec (s : select.State) (ev : select.Event) (now : Std.U64) :
    select.record s ev now ⦃ s' =>
      s'.selected = s.selected ∧ s'.manual_until = s.manual_until ⦄ := by
  rcases s with ⟨sel, pol, ua, ba, us, bs, mu⟩
  cases ev <;> simp [select.record] <;> (repeat' split_ifs) <;> simp

@[step]
theorem auto_spec (s : select.State) (now : Std.U64) :
    select.auto s now ⦃ s' r =>
      (r = select.Reason.Unchanged ↔ s'.selected = s.selected) ∧
      r ≠ select.Reason.Manual ∧
      (now.val < s.manual_until.val → s'.selected = s.selected) ∧
      (s.manual_until.val ≤ now.val → s'.selected = want s) ⦄ := by
  unfold select.auto select.locked
  simp only [bind_ok]
  by_cases h : now < s.manual_until
  · have h' : now.val < s.manual_until.val := by scalar_tac
    simp only [h, decide_true, ite_true, spec_ok, uncurry'_pair]
    refine ⟨by simp, by simp, fun _ => trivial, fun h2 => by scalar_tac⟩
  · have h' : s.manual_until.val ≤ now.val := by scalar_tac
    simp only [h, decide_false, Bool.false_eq_true, ite_false]
    step as ⟨d, hd⟩
    simp only [source_eq, bind_ok]
    by_cases h2 : d = s.selected
    · simp only [h2, decide_true, ite_true, spec_ok, uncurry'_pair]
      refine ⟨by simp, by simp, fun h3 => by scalar_tac, fun _ => by simp_all⟩
    · simp only [h2, decide_false, Bool.false_eq_true, ite_false, spec_ok, uncurry'_pair]
      refine ⟨by simp, by simp, fun h3 => by scalar_tac, fun _ => hd⟩

@[step]
theorem manual_spec (s : select.State) (src : select.Source) (now lock : Std.U64) :
    select.manual s src now lock ⦃ s' r =>
      s'.selected = src ∧ s'.manual_until.val = min (now.val + lock.val) U64.max ∧
      (r = select.Reason.Unchanged ↔ s'.selected = s.selected) ∧
      r ≠ select.Reason.Auto ⦄ := by
  rcases s with ⟨sel, pol, ua, ba, us, bs, mu⟩
  cases src <;> simp [select.manual, lift] <;> split_ifs <;> simp_all [eq_comm]

/-- Activity tracking, as a pure function: an input that becomes active
    records the time it started; `SetPolicy` changes the policy. -/
def recordP (s : select.State) (ev : select.Event) (now : Std.U64) : select.State :=
  match ev with
  | .UsbActive a =>
    if a ∧ ¬ s.usb_active then { s with usb_active := true, usb_since := now }
    else { s with usb_active := a }
  | .BtActive a =>
    if a ∧ ¬ s.bt_active then { s with bt_active := true, bt_since := now }
    else { s with bt_active := a }
  | .SetPolicy p => { s with policy := p }
  | .Manual _ => s
  | .Tick => s

theorem recordP_selected (s : select.State) (ev : select.Event) (now : Std.U64) :
    (recordP s ev now).selected = s.selected := by
  cases ev <;> simp only [recordP] <;> (repeat' split) <;> rfl

theorem recordP_manual_until (s : select.State) (ev : select.Event) (now : Std.U64) :
    (recordP s ev now).manual_until = s.manual_until := by
  cases ev <;> simp only [recordP] <;> (repeat' split) <;> rfl

theorem record_eq (s : select.State) (ev : select.Event) (now : Std.U64) :
    select.record s ev now = ok (recordP s ev now) := by
  rcases s with ⟨sel, pol, ua, ba, us, bs, mu⟩
  cases ev <;> simp [select.record, recordP] <;> (repeat' split_ifs) <;> simp_all

/-- Selector step, summarised: what every caller may rely on. -/
@[step]
theorem step_spec (s : select.State) (ev : select.Event) (now lock : Std.U64) :
    select.step s ev now lock ⦃ s' r =>
      (r = select.Reason.Unchanged ↔ s'.selected = s.selected) ∧
      -- FR-SEL-4: a manual choice takes effect at once and locks until now + lock
      (∀ src, ev = select.Event.Manual src →
        s'.selected = src ∧ s'.manual_until.val = min (now.val + lock.val) U64.max) ∧
      -- FR-SEL-4: no automatic switch while locked
      ((∀ src, ev ≠ select.Event.Manual src) → now.val < s.manual_until.val →
        s'.selected = s.selected) ∧
      -- FR-SEL-2/3: otherwise the policy decides, on the updated activity
      ((∀ src, ev ≠ select.Event.Manual src) → s.manual_until.val ≤ now.val →
        s'.selected = want (recordP s ev now)) ⦄ := by
  unfold select.step
  cases ev
  case Manual src =>
    simp only []
    step as ⟨s', r, h1, h2, h3, _⟩
    refine ⟨h3, fun src' h => ?_, fun h => absurd rfl (h src), fun h => absurd rfl (h src)⟩
    cases h
    exact ⟨h1, h2⟩
  all_goals (
    simp only [record_eq, bind_ok]
    step as ⟨s', r, h1, _, h3, h4⟩
    rw [recordP_selected] at h1 h3
    rw [recordP_manual_until] at h3 h4
    refine ⟨h1, ?_, fun _ hl => h3 hl, fun _ hl => h4 hl⟩
    intro _ h
    simp at h)

/-- The step never fails (NFR-V-2). -/
theorem step_total (s : select.State) (ev : select.Event) (now lock : Std.U64) :
    select.step s ev now lock ⦃ _ _ => True ⦄ :=
  spec_mono (step_spec s ev now lock) (fun _ _ => trivial)

/-- FR-SEL-5 (composition): whatever holds of the mute sequencer's response
    to a request (`P`) holds after every selector step that changes the
    selection; a step that does not change it leaves the mute state alone. -/
theorem switch_requests_mute (s : system.State) (ev : select.Event) (now : Std.U64)
    (cfg : system.Config) (P : mute.State → mute.Action → Prop)
    (hP : mute.step s.mute mute.Event.Request now cfg.hold_us ⦃ m a => P m a ⦄) :
    system.select_step s ev now cfg ⦃ s' o =>
      (s'.sel.selected ≠ s.sel.selected → P s'.mute o.action) ∧
      (s'.sel.selected = s.sel.selected → s'.mute = s.mute ∧ o.action = mute.Action.None) ⦄ := by
  rcases s with ⟨sel, mt⟩
  unfold system.select_step
  step as ⟨sel', r, hr, _, _, _⟩
  cases r with
  | Unchanged =>
    simp only [spec_ok]
    have := hr.mp rfl
    exact ⟨fun h => absurd this h, fun _ => by simp⟩
  | _ =>
    step with hP as ⟨m, a, hma⟩
    refine ⟨fun _ => hma, fun h => ?_⟩
    exact absurd (hr.mpr h) (by simp)

/-- FR-SEL-5 corollary: a switch while playing always starts the mute ramp
    before anything else happens (so the switch itself is never heard). -/
theorem switch_while_playing_mutes (s : system.State) (ev : select.Event) (now : Std.U64)
    (cfg : system.Config) (hp : s.mute.phase = mute.Phase.Playing) :
    system.select_step s ev now cfg ⦃ s' o =>
      s'.sel.selected ≠ s.sel.selected →
        o.action = mute.Action.StartMute ∧ s'.mute.phase = mute.Phase.Muting ⦄ := by
  have h := switch_requests_mute s ev now cfg
    (fun m a => a = mute.Action.StartMute ∧ m.phase = mute.Phase.Muting)
    (Proofs.Mute.request_starts_mute s.mute now cfg.hold_us hp)
  exact spec_mono h (fun ⟨_, _⟩ h' => h'.1)

/-- FR-SEL-5 corollary: a switch while already muted keeps the output muted
    (FR-MUTE-3 applied to switches). -/
theorem switch_while_muted_stays_muted (s : system.State) (ev : select.Event) (now : Std.U64)
    (cfg : system.Config) (hm : s.mute.phase ≠ mute.Phase.Playing) :
    system.select_step s ev now cfg ⦃ s' _ => s'.mute.phase ≠ mute.Phase.Playing ⦄ := by
  have h := switch_requests_mute s ev now cfg
    (fun m _ => m.phase ≠ mute.Phase.Playing ∧ m.phase ≠ mute.Phase.Holding)
    (spec_mono (Proofs.Mute.request_while_muted s.mute now cfg.hold_us) (fun ⟨_, _⟩ h' => h' hm))
  refine spec_mono h (fun x hx => ?_)
  rcases x with ⟨s', o⟩
  simp only [uncurry'_pair] at hx ⊢
  by_cases hc : s'.sel.selected = s.sel.selected
  · rw [(hx.2 hc).1]; exact hm
  · exact (hx.1 hc).1

end Proofs.Select
