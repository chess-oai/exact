/-
Well-typed programs don't go wrong.

`ConfigOK p c` is a well-typed configuration: root slots present and of
their types, settled derives and resources of theirs, every live row's
slots of theirs, every rendered element's handlers naming an existing
action with typed curried arguments, every timer running an existing action. For a program the checker accepts (`check p = true`):

* every reachable configuration is `ConfigOK` (`reachable_configOK`);
* every step from one — `dispatch` or `advance`, whatever the oracle —
  lands in a `ConfigOK` configuration and either commits or fails for a
  `Legitimate` reason: never a type error, an unbound name or a `pending`
  read (`step_sound`; with boot, `dont_go_wrong` in `Contract.BootSound`).
-/
import Contract.RenderSound
import Contract.SettleComplete
import Contract.TypeCheck

namespace Contract

/-! ## Legitimate failures -/

/-- Why a step of a well-typed program may fail. Every refusal or poison
is one of these (`Legitimate.of_strict`): there is no constructor for a
type error (`Err.type`), an unbound name (`Err.unbound`) or a `pending`
read — a step reads only settled values (`settle_complete`), and
settlement waits on its `pending` reads rather than failing with them.

* `refused` covers the data seam (an oracle with no answer for a call, a
  source or mutation answering a value of the wrong shape), a number that
  is not finite crossing a boundary (a derive, a slot written or
  initialized, a source's or action's argument, a row key: `ValTy` admits
  NaN and the infinities, `conforms` does not; a value of another type at a
  derive, a slot written or a slot initialized is `Err.type`, `unfit`), the host's own input (no element with
  that `testId`, no handler for that event, a payload that does not fit the
  action's remaining parameters), the router (a forged router value
  committed, a verb or read of a value of the shape `Router` that is not a
  valid router, `searchParam` of a forged entry, an empty or dot path
  segment, a launch of `/` the table refuses), a row slot read or written
  outside its row, a cycle among derives and resources, resource limits
  (the interpreter's fuel, the timer fire limit), and a configuration
  already poisoned.
* `unsupported` is what the semantics leaves out (`format*`, geometry
  reads, a payload for a form control, a source the runner answers from its
  transport or MIDI ports). -/
inductive Legitimate : Err → Prop
  | refused (why : String) : Legitimate (.refused why)
  | unsupported (what : String) : Legitimate (.unsupported what)

theorem Legitimate.of_strict {e : Err} (h : Strict e) : Legitimate e := by
  obtain ⟨h, hn⟩ := h
  cases e <;> simp [Legit] at h hn <;> constructor

theorem Legitimate.strict {e : Err} (h : Legitimate e) : Strict e := by
  cases h <;> exact ⟨trivial, by simp⟩

theorem Legitimate.not_type {e : Err} (h : Legitimate e) : ∀ w, e ≠ .type w := by
  intro w he; subst he; cases h

theorem Legitimate.not_unbound {e : Err} (h : Legitimate e) : ∀ x, e ≠ .unbound x := by
  intro x he; subst he; cases h

theorem Legitimate.not_pending {e : Err} (h : Legitimate e) : e ≠ .pending := by
  intro he; subst he; cases h

/-- A step's outcome is a commit, or a refusal or poison for a legitimate
reason. -/
def OutcomeOK : Outcome → Prop
  | .ok => True
  | .refused e => Legitimate e
  | .poisoned e => Legitimate e

theorem OutcomeOK.afterRefusal {later : Outcome} {e : Err} (h : OutcomeOK later) (he : Legitimate e) :
    OutcomeOK (later.afterRefusal e) := by
  cases later with
  | ok => exact he
  | poisoned => exact h
  | refused => dsimp only [Outcome.afterRefusal]; split <;> assumption

/-! ## Well-typed configurations -/

/-- Every timer runs an existing action; a root task's gate, key and computed
delay are well typed (LLP 1092 D8, D9). Child tasks read their instance's frame. -/
def TimersOK (p : Program) (timers : List Timer) : Prop :=
  ∀ tm ∈ timers, (∃ a, p.actions.find? (·.name == tm.action) = .some a) ∧
    (tm.owner = .none →
      (∀ e ∈ tm.gate.toList ++ tm.key.toList, ∃ u, HasTy p (compScope p) [] e u) ∧
      (∀ d, tm.delay = .some d → ∃ u, HasTy p (compScope p) [] d u ∧ u.le .number = true))

/-- The gate step keeps timers well formed: it moves only their deadlines. -/
theorem TimersOK.gateStep {p : Program} {ts ts' slots st now store view} (h : TimersOK p ts)
    (hg : gateStep p slots st now ts store view = .ok ts') : TimersOK p ts' := fun tm' hm => by
  obtain ⟨tm, htm, ha, hgate, hkey, howner, hdelay⟩ := gateStep_mem hg tm' hm
  obtain ⟨hact, hgk⟩ := h tm htm
  exact ⟨by rw [ha]; exact hact, by rw [hgate, hkey, howner, hdelay]; exact hgk⟩

/-- A well-typed configuration. Its slots are present and every derive and
resource settled, unless nothing can run (no element, no timer: the
configuration of a refused boot). -/
structure ConfigOK (p : Program) (c : Config) : Prop where
  slots : SlotsOK p c.slots
  present : (SlotsPresent p c.slots ∧ Complete p c.settled) ∨
    (c.view = [] ∧ c.timers = [] ∧ c.armed = [] ∧ c.queued = [] ∧ c.nexts = [] ∧ c.sendRows = [])
  settled : SettledOK p c.settled
  store : StoreOK p c.store
  view : ViewOK p c.view
  timers : TimersOK p c.timers

theorem ConfigOK.empty {p : Program} : ConfigOK p Config.empty :=
  ⟨SlotsOK.nil, .inr ⟨rfl, rfl, rfl, rfl, rfl, rfl⟩, SettledOK.empty, StoreOK.nil, ViewOK.nil, fun _ h => nomatch h⟩

/-- With nothing waiting, the scan arms no `next`. -/
theorem armNexts_nexts {p : Program} {c : Config} (hq : c.queued = []) :
    (c.armNexts p).nexts = c.nexts := by
  unfold Config.armNexts
  simp only [hq, List.any_nil, Bool.and_false, Bool.false_and, Bool.false_eq_true, ite_false]
  generalize c.nexts = ns
  induction p.mutations generalizing ns with
  | nil => rfl
  | cons m ms ih => exact ih ns

/-- The scan after a commit keeps a configuration well typed. -/
theorem ConfigOK.armNexts {p : Program} {c : Config} (hc : ConfigOK p c) : ConfigOK p (c.armNexts p) := by
  refine ⟨hc.slots, ?_, hc.settled, hc.store, hc.view, hc.timers⟩
  rcases hc.present with h | ⟨hv, ht, ha, hq, hn, hs⟩
  · exact .inl h
  · exact .inr ⟨hv, ht, ha, hq, by rw [armNexts_nexts hq, hn], hs⟩

/-- The environment an action or a handler's arguments evaluate in. -/
theorem ConfigOK.envGood {p : Program} {c : Config} (hc : ConfigOK p c) (hpres : SlotsPresent p c.slots)
    (rows : List RowId) : EnvGood p (actionEnv p c rows) :=
  EnvGood.withOwned ⟨rfl, hc.slots, hpres, hc.store.rowSlots rows, hc.settled.1, hc.settled.2⟩

/-- Every resource is settled in the environment an action reads. -/
theorem Complete.actionEnv {p : Program} {c : Config} (h : Complete p c.settled) (rows : List RowId) :
    Complete p { derives := (actionEnv p c rows).derives, resources := (actionEnv p c rows).resources } :=
  Complete.withOwned ⟨h.1, h.2⟩

/-! ## Pieces of a commit -/

theorem agree_of_conforms {p : Program} (hp : WellTyped p) :
    ∀ {params : List (String × Ty)} {args : List Value}, params.length = args.length →
      (params.zip args).all (fun (q, v) => argOk p q v) = true →
      (∀ q ∈ params, q.2.complete = true) → Agree p ((params.map (·.1)).zip args) params
  | [], [], _, _, _ => .nil
  | (x, t) :: params, v :: args, hl, hc, hcomp => by
    simp only [List.zip_cons_cons, List.all_cons, Bool.and_eq_true] at hc
    simp only [List.map_cons, List.zip_cons_cons]
    exact .cons (argOk_valTy hp.shapes hc.1 (hcomp (x, t) (by simp)))
      (agree_of_conforms hp (by simpa using hl) hc.2 fun q hq => hcomp q (by simp [hq]))
  | [], _ :: _, hl, _, _ | _ :: _, [], hl, _, _ => by simp at hl

/-- Forgetting a request's arguments keeps every row's slots typed. -/
theorem StoreOK.refreshOwned {p : Program} {rows : List RowId} {store : RowStore} {names : List String}
    (h : StoreOK p store) : StoreOK p (Contract.refreshOwned p store rows names) := by
  unfold Contract.refreshOwned
  induction names generalizing store with
  | nil => exact h
  | cons x names ih =>
    simp only [List.foldl_cons]
    apply ih
    split
    · exact h
    · split
      · intro i s hm
        simp only [List.mem_map] at hm
        obtain ⟨⟨i', s'⟩, hm', he⟩ := hm
        split at he
        · simp only [Prod.mk.injEq] at he; obtain ⟨rfl, rfl⟩ := he
          exact fun y w hy => h _ _ hm' y w (List.mem_filter.mp hy).1
        · simp only [Prod.mk.injEq] at he; obtain ⟨rfl, rfl⟩ := he
          exact h _ _ hm'
      · exact h

theorem StoreOK.applyRowWrites {p : Program} {rows : List RowId} :
    ∀ {store : RowStore} {ws : List (String × Value)}, StoreOK p store →
      (∀ w ∈ ws, conforms p w.2 (slotTy p w.1) = true) → StoreOK p (Contract.applyRowWrites p store rows ws)
  | store, [], h, _ => h
  | store, (x, v) :: ws, h, hw => by
    simp only [Contract.applyRowWrites, List.foldl_cons]
    refine StoreOK.applyRowWrites (ws := ws) ?_ fun w hm => hw w (by simp [hm])
    have hv := hw (x, v) (by simp)
    split
    · intro i s hm
      simp only [List.mem_map] at hm
      obtain ⟨⟨i', s'⟩, hm', he⟩ := hm
      split at he
      · simp only [Prod.mk.injEq] at he; obtain ⟨rfl, rfl⟩ := he
        exact (h _ _ hm').setSlot hv
      · simp only [Prod.mk.injEq] at he; obtain ⟨rfl, rfl⟩ := he
        exact h _ _ hm'
    · exact h

/-- What boot's first settlement reads, in an environment whose root slots outside
`lifted p` are present and of their types: `SettleHyps` with `lateReady = false`. -/
theorem settleEnvOK_early {p : Program} (hp : WellTyped p) {slots : List (String × Value)} {now : F64}
    (hpres : ∀ x, lifted p x = false → ((∃ st ∈ p.states, st.name = x ∧ st.owner = .none) ∨
      ∃ m ∈ p.mutations, m.name = x) → x ∈ slots.map (·.1))
    (hslots : ∀ x v, (x, v) ∈ slots → lifted p x = false → ValTy p v (slotTy p x)) :
    SettleHyps p slots now false := by
  refine ⟨⟨hp.fns, hp.routeShapes⟩, fun d hd => hp.derives d hd,
    fun r hr hown _ => (hp.resources r hr hown).imp fun _ h => h.1, hp.resourceEachRoot,
    fun r hr hown _ => hp.resourceGates r hr hown, fun st hst => ?_, fun h => nomatch h⟩
  have := envOKE_gen (E := Legit) (L := lifted p)
    (env := { prog := p, slots, derives := st.derives, resources := st.resources, now, idle := st.idle })
    hp (fun _ h _ => h) rfl hpres hslots RowsOK.nil hst (.inl trivial)
  exact ⟨this.1, fun x t hx => GoodR.of_goodW (this.2.1 x t hx)⟩

/-- What settlement reads once the late slots exist: `SettleHyps` with `lateReady = true`. -/
theorem settleEnvOK {p : Program} (hp : WellTyped p) {slots : List (String × Value)} {now : F64}
    (hpres : SlotsPresent p slots) (hs : SlotsOK p slots) :
    SettleHyps p slots now true := by
  refine ⟨⟨hp.fns, hp.routeShapes⟩, fun d hd => hp.derives d hd,
    fun r hr hown _ => (hp.resources r hr hown).imp fun _ h => h.1, hp.resourceEachRoot,
    fun r hr hown _ => hp.resourceGates r hr hown, fun st hst => ?_, fun _ st hst => ?_⟩
  · have := envOKE_gen (E := Legit) (L := lifted p)
      (env := { prog := p, slots, derives := st.derives, resources := st.resources, now, idle := st.idle })
      hp (fun _ h _ => h) rfl (hpres.of _) (fun _ _ hx _ => hs.valTy hp hx) RowsOK.nil hst (.inl trivial)
    exact ⟨this.1, fun x t hx => GoodR.of_goodW (this.2.1 x t hx)⟩
  · have := envOKE_gen (E := Legit) (L := ownedState p)
      (env := { prog := p, slots, derives := st.derives, resources := st.resources, now, idle := st.idle })
      hp (fun _ h _ => h) rfl (hpres.of _) (fun _ _ hx _ => hs.valTy hp hx) RowsOK.nil hst (.inl trivial)
    exact ⟨this.1, fun x t hx => GoodR.of_goodW (this.2.1 x t hx)⟩

/-- Settle and render against well-typed slots: settlement fails only
legitimately (never `pending`) and settles well-typed values, every derive
and resource; rendering fails only legitimately and renders a well-typed
view and row store. -/
theorem update_good {p : Program} (hp : WellTyped p) {o slots store now prev force view}
    (hs : SlotsOK p slots) (hpres : SlotsPresent p slots) (hstore : StoreOK p store)
    (hprev : SettledOK p prev) :
    GoodW Strict (fun r => SettledOK p r.1 ∧ Complete p r.1 ∧
        GoodW Strict (fun r => ViewOK p r.1 ∧ StoreOK p r.2) r.2)
      (update p o slots store now prev force view) := by
  have N := Names.of hp.names
  unfold update
  cases hst : settle p o slots now prev force with
  | error e =>
    have := settle_strict (o := o) (now := now) (force := force) (lateReady := true) N.resources
      (settleEnvOK hp hpres hs) hprev
    rw [hst] at this; exact this
  | ok st =>
    have hok := settle_settledOK N.resources hprev hst
    have hc := settle_complete hst
    refine ⟨hok, hc, ?_⟩
    exact renderTabs_good hp (E := Strict) (fun _ h hn => ⟨h, hn⟩) fuel
      ⟨rfl, hs, hpres, RowsOK.nil, hok⟩ (.inl hc) hstore

theorem mapM_goodW {α β} {E : Err → Prop} {f : α → Result β} : ∀ {xs : List α},
    (∀ x ∈ xs, GoodW E (fun _ => True) (f x)) → GoodW E (fun _ => True) (xs.mapM f)
  | [], _ => trivial
  | x :: xs, h => by
    simp only [List.mapM_cons]
    exact GoodW.bind (h x (by simp)) fun _ _ =>
      GoodW.bind (mapM_goodW fun y hy => h y (by simp [hy])) fun _ _ => trivial

/-! ## Gated tasks (LLP 1092) -/

theorem GoodW.map {α β} {E : Err → Prop} {P : α → Prop} {Q : β → Prop} {r : Result α} {f : α → β}
    (h : GoodW E P r) (hf : ∀ a, P a → Q (f a)) : GoodW E Q (f <$> r) := by
  cases r with
  | ok a => exact hf a h
  | error e => exact h

/-- The gate step fails only legitimately: every root gate, key and computed
delay is well typed in the component's scope, and an invalid key or delay is a refusal. -/
theorem gateStep_good {p : Program} (hp : WellTyped p) {slots st now ts store view}
    (henv : EnvOKE p Strict (compScope p)
      { prog := p, slots, derives := st.derives, resources := st.resources, now, idle := st.idle })
    (hts : TimersOK p ts) : GoodW Strict (fun _ => True) (gateStep p slots st now ts store view) := by
  have hfn : ProgOK p := ⟨hp.fns, hp.routeShapes⟩
  have hE : ∀ e, Legit e → e ≠ .pending → Strict e := fun _ h hn => ⟨h, hn⟩
  unfold gateStep
  refine mapM_goodW fun tm htm => ?_
  unfold gateTask
  split
  case h_2 =>
    split
    · trivial
    · exact ⟨trivial, by simp⟩
    · exact ⟨trivial, by simp⟩
    · exact ⟨trivial, by simp⟩
  next ho =>
  obtain ⟨hgk, hdl⟩ := (hts tm htm).2 ho
  unfold gateTimer
  split
  · trivial
  · refine GoodW.bind (P := fun _ => True) ?_ fun on _ => ?_
    · unfold gateOn
      split
      · trivial
      · next g hgate =>
        obtain ⟨u, hu⟩ := hgk g (by simp [hgate])
        exact GoodW.bind (eval_sound_E hfn hE henv LocalsOK.nil hu) fun _ _ => trivial
    · split
      · trivial
      · refine GoodW.bind (P := fun _ => True) ?_ fun key _ => ?_
        · unfold gateKey
          split
          · trivial
          · next k hkey =>
            obtain ⟨u, hu⟩ := hgk k (by simp [hkey])
            exact GoodW.bind (eval_sound_E hfn hE henv LocalsOK.nil hu) fun v _ =>
              GoodW.bind (rowKey_good hE v) fun _ _ => trivial
        · split
          · trivial
          · split
            · trivial
            · refine GoodW.bind (P := fun _ => True) ?_ fun _ _ => trivial
              split
              · next d hdelay =>
                obtain ⟨u, hu, hle⟩ := hdl d hdelay
                unfold gateDelay
                refine GoodW.bind (eval_sound_E hfn hE henv LocalsOK.nil hu) fun v hv => ?_
                obtain ⟨ms, rfl⟩ := (ValTy.mono hv hle).num_inv
                dsimp only
                split
                · trivial
                · exact ⟨trivial, by simp⟩
              · trivial

/-! ## Actions -/

/-- A send of a child's mutation refuses legitimately or answers. -/
theorem sendOwned_good {p : Program} {o : Oracle} {rows : List RowId} (s : String × String × List Value) :
    GoodW Strict (fun _ => True) (sendOwned p o rows s) := by
  obtain ⟨m, src, vs⟩ := s
  simp only [sendOwned]
  split
  · simp only [throw, throwThe, MonadExceptOf.throw, bind, Except.bind, GoodW]; exact ⟨trivial, by simp⟩
  · split
    · refine GoodW.bind (ask_legit o src vs "") fun v _ => ?_
      split
      · simp only [throw, throwThe, MonadExceptOf.throw, bind, Except.bind, GoodW]; exact ⟨trivial, by simp⟩
      · trivial
    · simp only [throw, throwThe, MonadExceptOf.throw, GoodW]; exact ⟨trivial, by simp⟩

/-- A child's send returns a reply of the mutation's answer type. -/
theorem sendOwned_ok {p : Program} {o : Oracle} {rows : List RowId} {s r}
    (h : sendOwned p o rows s = .ok r) :
    r.1 = s.1 ∧ conforms p r.2.2 (((p.mutations.find? (·.name == s.1)).map (·.ty)).getD .unknown) = true := by
  obtain ⟨m, src, vs⟩ := s
  simp only [sendOwned] at h
  split at h
  · simp [throw, throwThe, MonadExceptOf.throw, bind, Except.bind] at h
  split at h
  · simp only [Except.bind_ok_iff] at h
    obtain ⟨v, -, h⟩ := h
    split at h
    · obtain ⟨_, h', _⟩ := Except.bind_ok_iff.mp h; cases h'
    · next hc =>
      simp only [Except.pure_ok_iff] at h
      subst h
      exact ⟨rfl, by simpa using hc⟩
  · simp [throw, throwThe, MonadExceptOf.throw] at h

/-- **An action is safe.** In a well-typed configuration whose slots are
present, running an action that exists lands in a well-typed
configuration, and commits, or refuses or poisons legitimately. -/
theorem runAction_sound {p : Program} (hp : WellTyped p) {o c name args rows c' out}
    (hc : ConfigOK p c) (hlive : SlotsPresent p c.slots ∧ Complete p c.settled)
    (hname : ∃ a, p.actions.find? (·.name == name) = .some a)
    (h : runAction p o c name args rows = (c', out)) : ConfigOK p c' ∧ OutcomeOK out := by
  have hfn : ProgOK p := ⟨hp.fns, hp.routeShapes⟩
  obtain ⟨hpres, hcomp⟩ := hlive
  have refusedS : ∀ w, Strict (.refused w) := fun _ => ⟨trivial, by simp⟩
  have keep : ∀ {e}, (c, Outcome.refused e) = (c', out) → Strict e → ConfigOK p c' ∧ OutcomeOK out :=
    fun h' he => by
      simp only [Prod.mk.injEq] at h'; rw [← h'.1, ← h'.2]; exact ⟨hc, Legitimate.of_strict he⟩
  simp only [runAction] at h
  split at h
  · exact keep h (refusedS _)
  split at h
  · next hnone => obtain ⟨a, ha⟩ := hname; rw [ha] at hnone; cases hnone
  next a ha =>
  have ham := List.mem_of_find?_eq_some ha
  split at h
  · exact keep h (refusedS _)
  next hlen =>
  split at h
  · exact keep h (refusedS _)
  next hconf =>
  have hloc : LocalsOK p a.params.reverse ((a.params.map (·.1)).zip args).reverse :=
    (Agree.reverse (agree_of_conforms hp (by simpa using hlen) (by simpa using hconf)
      (hp.params a ham))).localsOK
  have hexec := exec_sound_E (n := fuel) hfn (fun _ h hn => ⟨h, hn⟩) hp.actions ((hc.envGood hpres rows).envOKE hp (hcomp.actionEnv rows)) hloc
    (hp.actions a ham)
  unfold actionEnv at hexec
  split at h
  · next e he => rw [he] at hexec; exact keep h hexec
  next fx hx =>
  rw [hx] at hexec
  split at h
  · exact keep h (refusedS _)
  split at h
  · next e he =>
    refine keep h ?_
    have : GoodW Strict (fun _ => True) ((splitSends p c fx.sends).1.mapM fun (m, src, vs) => do
        let v ← o.ask src vs
        let ty := ((p.mutations.find? (·.name == m)).map (·.ty)).getD .unknown
        if !conforms p v ty then throw (Err.refused s!"mutation `{m}` answered with the wrong shape")
        pure (m, v)) := by
      refine mapM_goodW fun ⟨m, src, vs⟩ _ => GoodW.bind (ask_legit o src vs "") fun v _ => ?_
      dsimp only
      split
      · simp only [throw, throwThe, MonadExceptOf.throw, bind, Except.bind, GoodW]; exact refusedS _
      · trivial
    rw [he] at this; exact this
  next answered hans =>
  have hsends := (exec_sound hx).sends (hp.slotTyped.sends a ham) (by simp) rfl hp.slotTyped.sends
  split at h
  · next e he =>
    refine keep h ?_
    have : GoodW Strict (fun _ => True)
        ((fx.sends.filter fun s => isOwnedMutation p s.1).mapM (sendOwned p o rows)) :=
      mapM_goodW fun s _ => sendOwned_good s
    rw [he] at this; exact this
  next sent hsent =>
  -- Each of the instances' answers is of its mutation's slot type.
  have hsentOK : ∀ w ∈ sent.map (fun (s : String × RowId × Value) => (s.1, Value.some s.2.2)),
      conforms p w.2 (slotTy p w.1) = true := by
    intro w hw
    obtain ⟨r, hmem, rfl⟩ := List.mem_map.mp hw
    obtain ⟨s, hs, hf⟩ := mapM_mem hsent _ hmem
    obtain ⟨hname, hconf⟩ := sendOwned_ok hf
    have hm := hsends _ (List.mem_filter.mp hs).1
    rw [← hname] at hconf
    obtain ⟨hty, md, hmd⟩ := slotTy_mutation hp.names (hname ▸ hm)
    simp only [hty, conforms]
    simpa using hconf
  split at h
  · have hfx : FxOK p fx := hexec
    have hall : ((fx.writes ++ fx.rowWrites).all fun (x, v) => typed p v (slotTy p x)) = true := by
      simp only [List.all_eq_true]
      rintro ⟨x, v⟩ hm
      exact typed_of_valTy _ (hfx.1 _ hm)
    rw [unfit_typed hall] at h
    exact keep h (refusedS _)
  next hw =>
  let writes := answered.map (fun (m, v) => (m, Value.some v)) ++ fx.writes
  generalize hS : List.foldl _ c.slots writes = S at h
  have hSeq : S = applyWrites c.slots writes := by rw [← hS]; rfl
  subst hSeq
  simp only [Bool.not_eq_true', Bool.not_eq_false, List.all_eq_true] at hw
  have hrow : ∀ w ∈ sent.map (fun (s : String × RowId × Value) => (s.1, Value.some s.2.2)) ++ fx.rowWrites,
      conforms p w.2 (slotTy p w.1) = true := fun w hm => by
    rcases List.mem_append.mp hm with hm | hm
    · exact hsentOK w hm
    · exact hw w (List.mem_append_right _ hm)
  have hkeys := applyWrites_keys c.slots writes
  have hpres' : SlotsPresent p (applyWrites c.slots writes) := hpres.of_keys hkeys
  split at h
  · exact keep h (refusedS _)
  -- The slots after the commit, as `runAction_slotsOK` computes them.
  have hok : SlotsOK p (applyWrites c.slots writes) := by
    refine hc.slots.applyWrites fun w hw' => ?_
    simp only [writes, List.mem_append] at hw'
    rcases hw' with hw' | hw'
    · obtain ⟨answer, hanswer, rfl⟩ := List.mem_map.mp hw'
      obtain ⟨⟨m, src, vs⟩, hmem, hf⟩ := mapM_mem hans answer hanswer
      simp only [Except.bind_ok_iff] at hf
      obtain ⟨v, -, hf⟩ := hf
      split at hf
      · obtain ⟨_, h', _⟩ := Except.bind_ok_iff.mp hf; cases h'
      · next hconf =>
        simp only [Except.pure_ok_iff] at hf
        subst hf
        have hm := hsends _ (splitSends_sub hmem)
        obtain ⟨hty, md, hmd⟩ := slotTy_mutation hp.names hm
        simp only [hty, conforms]
        simpa using hconf
    · exact hw w (List.mem_append_left _ hw')
  have hup := update_good (view := c.view) (o := o) (now := c.now) (force := fx.refreshes) hp hok hpres'
    (StoreOK.refreshOwned (rows := rows) (names := fx.refreshes) (hc.store.applyRowWrites (rows := rows) hrow)) hc.settled
  split at h
  · next e he => rw [he] at hup; exact keep h hup
  next st r hu =>
  rw [hu] at hup
  obtain ⟨hst, hcm, hr⟩ := hup
  have hg : GoodW Strict (fun _ => True)
      (gateStep p (applyWrites c.slots writes) st c.now c.timers (r.toOption.map (·.2) |>.getD []) (r.toOption.map (·.1) |>.getD [])) :=
    gateStep_good hp (EnvGood.envOKE hp ⟨rfl, hok, hpres', RowsOK.nil, hst.1, hst.2⟩ hcm) hc.timers
  split at h
  · next e he => rw [he] at hg; exact keep h hg
  next timers ht =>
  cases r with
  | ok vl =>
    obtain ⟨view, live⟩ := vl
    obtain ⟨hv, hl⟩ := hr
    simp only [Prod.mk.injEq] at h
    obtain ⟨rfl, rfl⟩ := h
    exact ⟨⟨hok, .inl ⟨hpres', hcm⟩, hst, hl, hv, hc.timers.gateStep ht⟩, trivial⟩
  | error e =>
    simp only [Prod.mk.injEq] at h
    obtain ⟨rfl, rfl⟩ := h
    exact ⟨⟨hok, .inl ⟨hpres', hcm⟩, hst, StoreOK.refreshOwned (hc.store.applyRowWrites hrow), hc.view, hc.timers⟩,
      Legitimate.of_strict hr⟩

/-! ## A queued send's commit -/

/-- **A queued send's commit is safe** (LLP 1092 D3): it asks its source
as an action's send does, and commits, or refuses or poisons legitimately. -/
theorem nextCommit_sound {p : Program} (hp : WellTyped p) {o c m c' out}
    (hc : ConfigOK p c) (hlive : SlotsPresent p c.slots ∧ Complete p c.settled) (hq : isQueue p m = true)
    (h : nextCommit p o c m = (c', out)) : ConfigOK p c' ∧ OutcomeOK out := by
  obtain ⟨hpres, hcomp⟩ := hlive
  have refusedS : ∀ w, Strict (.refused w) := fun _ => ⟨trivial, by simp⟩
  have keep : ∀ {c₁ : Config} {e}, (c₁, Outcome.refused e) = (c', out) → ConfigOK p c₁ → Strict e →
      ConfigOK p c' ∧ OutcomeOK out := fun h' hc₁ he => by
    simp only [Prod.mk.injEq] at h'; rw [← h'.1, ← h'.2]; exact ⟨hc₁, Legitimate.of_strict he⟩
  have hc' : ∀ q s, ConfigOK p (Config.armNexts p { c with queued := q, stalled := s }) := fun _ _ =>
    ConfigOK.armNexts ⟨hc.slots, .inl ⟨hpres, hcomp⟩, hc.settled, hc.store, hc.view, hc.timers⟩
  have hmut : isMutation p m = true := by
    simp only [isQueue, List.any_eq_true, Bool.and_eq_true, beq_iff_eq] at hq
    obtain ⟨md, hmd, rfl, -⟩ := hq
    simp only [isMutation, List.any_eq_true, beq_iff_eq]
    exact ⟨md, hmd, rfl⟩
  simp only [nextCommit] at h
  split at h
  · exact keep h hc (refusedS _)
  split at h
  · simp only [Prod.mk.injEq] at h; obtain ⟨rfl, rfl⟩ := h; exact ⟨hc, trivial⟩
  next q src vs _ =>
  have hask := ask_legit o src vs ""
  split at h
  · next e he => rw [he] at hask; exact keep h (hc' _ c.stalled) hask
  next v _ =>
  split at h
  · exact keep h (hc' _ c.stalled) (refusedS _)
  next hconf =>
  have hok : SlotsOK p (setSlot c.slots m (.some v)) := by
    obtain ⟨hty, -⟩ := slotTy_mutation hp.names hmut
    exact hc.slots.applyWrites (ws := [(m, .some v)]) (by simpa [hty, conforms] using hconf)
  have hpres' : SlotsPresent p (setSlot c.slots m (.some v)) := hpres.of_keys (setSlot_keys _ _ _)
  split at h
  · exact keep h (hc' c.queued _) (refusedS _)
  have hup := update_good (view := c.view) (o := o) (now := c.now) (prev := c.settled) (force := []) hp hok hpres' hc.store
    hc.settled
  split at h
  · next e he => rw [he] at hup; exact keep h (hc' c.queued _) hup
  next st r hu =>
  rw [hu] at hup
  obtain ⟨hst, hcm, hr⟩ := hup
  have hg : GoodW Strict (fun _ => True) (gateStep p (setSlot c.slots m (.some v)) st c.now c.timers (r.toOption.map (·.2) |>.getD []) (r.toOption.map (·.1) |>.getD [])) :=
    gateStep_good hp (EnvGood.envOKE hp ⟨rfl, hok, hpres', RowsOK.nil, hst.1, hst.2⟩ hcm) hc.timers
  split at h
  · next e he => rw [he] at hg; exact keep h (hc' c.queued _) hg
  next timers ht =>
  cases r with
  | ok vl =>
    obtain ⟨view, live⟩ := vl
    obtain ⟨hv, hl⟩ := hr
    simp only [Prod.mk.injEq] at h
    obtain ⟨rfl, rfl⟩ := h
    exact ⟨⟨hok, .inl ⟨hpres', hcm⟩, hst, hl, hv, hc.timers.gateStep ht⟩, trivial⟩
  | error e =>
    simp only [Prod.mk.injEq] at h
    obtain ⟨rfl, rfl⟩ := h
    exact ⟨⟨hok, .inl ⟨hpres', hcm⟩, hst, hc.store, hc.view, hc.timers⟩, Legitimate.of_strict hr⟩

/-! ## Dispatch -/

/-- What a handler's arguments evaluate to, in a well-typed configuration:
values of types at most the action's leading parameters, or a legitimate
failure. So the action's arity and argument checks, on the curried part,
can refuse only a number that is not finite; the rest is the host's
payload. -/
theorem handler_args_good {p : Program} (hp : WellTyped p) {c : Config} {n : VNode} {h}
    (hc : ConfigOK p c) (hn : VNode.In n c.view) (hh : h ∈ n.handlers) :
    ∃ a, p.actions.find? (·.name == h.2.1) = .some a ∧ ∃ ts, Ty.lePrefix ts (a.params.map (·.2)) = true ∧
      (SlotsPresent p c.slots → Complete p c.settled →
        GoodW Strict (fun vs => ValTyL p vs ts) (evalList fuel (actionEnv p c n.rows) false n.locals h.2.2)) := by
  obtain ⟨a, ha, Γ, ts, hl, hts, hle⟩ := hc.view n hn h hh
  have hfn : ProgOK p := ⟨hp.fns, hp.routeShapes⟩
  exact ⟨a, ha, ts, hle, fun hpres hcomp =>
    evalList_sound_E hfn (fun _ h hn => ⟨h, hn⟩) ((hc.envGood hpres n.rows).envOKE hp (hcomp.actionEnv n.rows)) hl hts⟩

theorem VNode.In.ne_nil {n : VNode} {vs : List VNode} (h : VNode.In n vs) : vs ≠ [] := by
  cases h <;> simp

/-- **A dispatch is safe.** -/
theorem dispatch_sound {p : Program} (hp : WellTyped p) {o c target event payload c' out}
    (hc : ConfigOK p c) (h : dispatch p o c target event payload = (c', out)) :
    ConfigOK p c' ∧ OutcomeOK out := by
  have refusedS : ∀ w, Strict (.refused w) := fun _ => ⟨trivial, by simp⟩
  have keep : ∀ {e}, (c, Outcome.refused e) = (c', out) → Strict e → ConfigOK p c' ∧ OutcomeOK out :=
    fun h' he => by
      simp only [Prod.mk.injEq] at h'; rw [← h'.1, ← h'.2]; exact ⟨hc, Legitimate.of_strict he⟩
  simp only [dispatch] at h
  split at h
  · exact keep h (refusedS _)
  split at h
  · exact keep h (refusedS _)
  next n hn =>
  have hin := findTestId_in hn
  have hlive := hc.present.resolve_right fun ⟨hv, _, _⟩ => hin.ne_nil hv
  split at h
  · exact keep h (refusedS _)
  next ev a args hh =>
  obtain ⟨ad, had, ts, -, hargs⟩ := handler_args_good hp hc hin (List.mem_of_find?_eq_some hh)
  have hargs := hargs hlive.1 hlive.2
  simp only [actionEnv] at hargs
  split at h
  · exact keep h ⟨trivial, by simp⟩
  split at h
  · next e he => rw [he] at hargs; exact keep h hargs
  · exact runAction_sound hp hc hlive ⟨ad, had⟩ h

/-! ## Handler arguments at the action's boundary -/

mutual
/-- Every number in a value is finite. -/
def Value.Finite : Value → Prop
  | .num f => Number.isFinite f = true
  | .some v => Value.Finite v
  | .list xs => Value.FiniteAll xs
  | .record _ vs => Value.FiniteAll vs
  | _ => True
/-- Every number in each value is finite. -/
def Value.FiniteAll : List Value → Prop
  | [] => True
  | v :: vs => Value.Finite v ∧ Value.FiniteAll vs
end

/-- What separates `ValTy` from `conforms` is finiteness alone: a value of
a type whose numbers are finite passes the runtime check. -/
theorem conforms_of_valTy {p : Program} : ∀ (v : Value) {t : Ty}, ValTy p v t → v.Finite → conforms p v t = true
  | .num _, t, h, hf | .bool _, t, h, hf | .str _, t, h, hf | .unit, t, h, hf | .none, t, h, hf => by
    cases t <;> simp_all [ValTy, conforms, Value.Finite]
  | .some v, t, h, hf => by
    cases t <;> simp [ValTy] at h
    case option t => simp only [conforms]; exact conforms_of_valTy v h hf
  | .list xs, t, h, hf => by
    cases t <;> simp [ValTy] at h
    case list t => simp only [conforms]; exact all xs h hf
  | .record s vs, t, h, hf => by
    cases t <;> simp [ValTy] at h
    case record s' =>
      obtain ⟨rfl, sh, hsh, hfs⟩ := h
      simp only [conforms, hsh, beq_self_eq_true, Bool.true_and, Bool.and_eq_true, beq_iff_eq]
      exact ⟨hfs.length, fields vs sh.fields hfs hf⟩
where
  all : ∀ (xs : List Value) {t : Ty}, ValTys p xs t → Value.FiniteAll xs → conformsAll p xs t = true
    | [], _, _, _ => rfl
    | x :: xs, t, h, hf => by
      simp only [conformsAll, Bool.and_eq_true]
      exact ⟨conforms_of_valTy x h.1 hf.1, all xs h.2 hf.2⟩
  fields : ∀ (vs : List Value) (fs : List Field), FieldsTy p vs fs → Value.FiniteAll vs →
      conformsFields p vs fs = true
    | [], [], _, _ => rfl
    | v :: vs, f :: fs, h, hf => by
      simp only [conformsFields, Bool.and_eq_true]
      exact ⟨conforms_of_valTy v h.1 hf.1, fields vs fs h.2 hf.2⟩
    | [], _ :: _, _, _ => rfl
    | _ :: _, [], h, _ => by simp [FieldsTy] at h

/-- A handler's curried arguments, typed at most the action's leading
parameters and finite, pass the action's argument check, whatever
payload the host appends: what is left of the check is about the payload
alone (its arity and its values). -/
theorem curried_conform {p : Program} :
    ∀ {params : List (String × Ty)} {vs : List Value} {ts : List Ty} (payload : List Value),
      ValTyL p vs ts → Ty.lePrefix ts (params.map (·.2)) = true → Value.FiniteAll vs →
      vs.length ≤ params.length ∧
      ((params.zip (vs ++ payload)).all (fun (q, v) => argOk p q v) =
        ((params.drop vs.length).zip payload).all (fun (q, v) => argOk p q v))
  | params, [], [], payload, _, _, _ => by simp
  | (x, u) :: params, v :: vs, t :: ts, payload, hv, hle, hf => by
    simp only [ValTyL] at hv
    simp only [List.map_cons, Ty.lePrefix, Bool.and_eq_true] at hle
    obtain ⟨hl, he⟩ := curried_conform (params := params) payload hv.2 hle.2 hf.2
    refine ⟨by simpa using hl, ?_⟩
    simp only [List.cons_append, List.zip_cons_cons, List.all_cons, List.length_cons, List.drop_succ_cons]
    have hok : argOk p (x, u) v = true := by
      simp only [argOk]
      by_cases hx : hiddenParam x = true
      · simp only [hx, ↓reduceIte]; exact typed_of_valTy v (hv.1.mono hle.1)
      · simp only [hx, Bool.false_eq_true, ↓reduceIte]; exact conforms_of_valTy v (hv.1.mono hle.1) hf.1
    rw [hok, he, Bool.true_and]
  | [], _ :: _, _ :: _, _, _, hle, _ => by simp [Ty.lePrefix] at hle
  | _, [], _ :: _, _, hv, _, _ | _, _ :: _, [], _, hv, _, _ => by simp [ValTyL] at hv

/-! ## Moving the clock -/

theorem ConfigOK.withTimers {p : Program} {c : Config} (hc : ConfigOK p c)
    (hlive : SlotsPresent p c.slots ∧ Complete p c.settled)
    {ts : List Timer} (hts : TimersOK p ts) (t : F64) : ConfigOK p { c with timers := ts, now := t } :=
  ⟨hc.slots, .inl hlive, hc.settled, hc.store, hc.view, hts⟩

theorem ConfigOK.withNow {p : Program} {c : Config} (hc : ConfigOK p c) (t : F64) :
    ConfigOK p { c with now := t } :=
  ⟨hc.slots, hc.present, hc.settled, hc.store, hc.view, hc.timers⟩

theorem ConfigOK.withArmed {p : Program} {c : Config} (hc : ConfigOK p c)
    (hpres : SlotsPresent p c.slots ∧ Complete p c.settled)
    (ar : List (String × ArmedThen)) (t : F64) : ConfigOK p { c with armed := ar, now := t } :=
  ⟨hc.slots, .inl hpres, hc.settled, hc.store, hc.view, hc.timers⟩

theorem ConfigOK.withSendRows {p : Program} {c : Config} (hc : ConfigOK p c)
    (hpres : SlotsPresent p c.slots ∧ Complete p c.settled)
    (rs : List SendRow) (t : F64) : ConfigOK p { c with sendRows := rs, now := t } :=
  ⟨hc.slots, .inl hpres, hc.settled, hc.store, hc.view, hc.timers⟩

theorem ConfigOK.withNexts {p : Program} {c : Config} (hc : ConfigOK p c)
    (hpres : SlotsPresent p c.slots ∧ Complete p c.settled)
    (ns : List (String × F64)) (t : F64) : ConfigOK p { c with nexts := ns, now := t } :=
  ⟨hc.slots, .inl hpres, hc.settled, hc.store, hc.view, hc.timers⟩

/-- Nothing armed, no `then` due. -/
theorem dueThen_nil {p : Program} {t : F64} : dueThen p [] t = .none := by
  unfold dueThen
  generalize p.mutations = ms
  suffices ∀ (ms : List MutationDecl), ms.foldl _ Option.none = Option.none from this ms
  intro ms
  induction ms with
  | nil => rfl
  | cons m ms ih =>
    simp only [List.foldl_cons, List.find?_nil]
    cases m.andThen <;> exact ih

/-- No send rows, no instance's `then` due. -/
theorem dueOwned_nil {p : Program} {t : F64} : dueOwned p [] t = .none := by
  have : sendOrder p [] = [] := by simp [sendOrder, List.flatMap]
  simp [dueOwned, this]

/-- Nothing armed, no `next` due. -/
theorem dueNext_nil {p : Program} {t : F64} : dueNext p [] t = .none := by
  unfold dueNext
  generalize p.mutations = ms
  suffices ∀ (ms : List MutationDecl), ms.foldl _ Option.none = Option.none from this ms
  intro ms
  induction ms with
  | nil => rfl
  | cons m ms ih =>
    simp only [List.foldl_cons, List.find?_nil]
    cases m.queue <;> exact ih

/-- A mutation's `then` names an action of the program. -/
theorem thenAction_exists {p : Program} (hp : WellTyped p) {a : String} (ha : a ∈ thenActions p) :
    ∃ ad, p.actions.find? (·.name == a) = .some ad := by
  obtain ⟨m, hm, hma⟩ := List.mem_filterMap.mp ha
  obtain ⟨ad, had, -⟩ := hp.thenActions m hm a hma
  exact ⟨ad, had⟩

/-- A `then`'s commit, from a well-typed configuration whose slots are
present, is safe. -/
theorem thenCommit_sound {p : Program} (hp : WellTyped p) {o c a args rows ls reply c' out}
    (hc : ConfigOK p c) (hlive : SlotsPresent p c.slots ∧ Complete p c.settled)
    (ha : a ∈ thenActions p) (h : thenCommit p o c a args rows ls reply = (c', out)) :
    ConfigOK p c' ∧ OutcomeOK out := by
  simp only [thenCommit] at h
  split at h
  · exact runAction_sound hp hc hlive (thenAction_exists hp ha) h
  all_goals (simp only [Prod.mk.injEq] at h; obtain ⟨rfl, rfl⟩ := h; exact ⟨hc, by constructor⟩)

/-- So is an instance's send row's `then`. -/
theorem ownedThen_sound {p : Program} (hp : WellTyped p) {o c i a reply c' out}
    (hc : ConfigOK p c) (hlive : SlotsPresent p c.slots ∧ Complete p c.settled)
    (ha : a ∈ thenActions p) (h : ownedThen p o c i a reply = (c', out)) :
    ConfigOK p c' ∧ OutcomeOK out := by
  simp only [ownedThen] at h
  split at h
  · exact thenCommit_sound hp hc hlive ha h
  · simp only [Prod.mk.injEq] at h; obtain ⟨rfl, rfl⟩ := h; exact ⟨hc, trivial⟩

/-- A task evaluates its captures and runs in its current instance. -/
theorem timerCommit_sound {p : Program} (hp : WellTyped p) {o c tm c' out}
    (hc : ConfigOK p c) (hlive : SlotsPresent p c.slots ∧ Complete p c.settled)
    (ha : ∃ a, p.actions.find? (·.name == tm.action) = .some a)
    (h : timerCommit p o c tm = (c', out)) : ConfigOK p c' ∧ OutcomeOK out := by
  simp only [timerCommit, thenCommit] at h
  split at h
  · exact runAction_sound hp hc hlive ha h
  all_goals (simp only [Prod.mk.injEq] at h; obtain ⟨rfl, rfl⟩ := h; exact ⟨hc, by constructor⟩)

theorem advance_go_sound {p : Program} (hp : WellTyped p) {o applyChanges due pick finish}
    (hdue : ∀ c tm i, due c = Option.some (tm, i) → tm ∈ c.timers)
    (hpick : ∀ c m w a, pick c = Option.some (.andThen m w a) → a ∈ thenActions p ∧ c.armed ≠ [])
    (hpickO : ∀ c i w a, pick c = Option.some (.owned i w a) → a ∈ thenActions p ∧ c.sendRows ≠ [])
    (hpickN : ∀ c m w, pick c = Option.some (.next m w) → isQueue p m = true ∧ c.nexts ≠ [])
    (hfinish : ∀ c, ConfigOK p c → ConfigOK p (finish c).1 ∧ (finish c).2 = .ok) :
    ∀ n c, ConfigOK p c → ConfigOK p (advance.go p o applyChanges due pick finish n c).1 ∧
      OutcomeOK (advance.go p o applyChanges due pick finish n c).2
  | 0, c, hc => by
    rw [advance.go]
    split
    · obtain ⟨h1, h2⟩ := hfinish c hc; rw [h2]; exact ⟨h1, trivial⟩
    · exact ⟨hc, Legitimate.refused _⟩
  | n + 1, c, hc => by
    rw [advance.go]
    split
    · exact ⟨hc, Legitimate.refused _⟩
    split
    next m w hpk =>
      dsimp only
      generalize hr : nextCommit p o
        { c with nexts := c.nexts.filter (·.1 != m), now := if c.now < w then w else c.now } m = r
      obtain ⟨c₂, out₂⟩ := r
      -- A `next` is armed, so the slots are present (a refused boot's
      -- configuration has none).
      have hpres := hc.present.resolve_right fun ⟨_, _, _, _, hn, _⟩ => (hpickN c m w hpk).2 hn
      have hc₁ := hc.withNexts hpres (c.nexts.filter (·.1 != m)) (if c.now < w then w else c.now)
      obtain ⟨hc₂, hout₂⟩ := nextCommit_sound hp hc₁ hpres (hpickN c m w hpk).1 hr
      cases out₂ with
      | ok => exact advance_go_sound hp hdue hpick hpickO hpickN hfinish n c₂ hc₂
      | refused =>
        dsimp only [resumeRefused]
        split
        · obtain ⟨hs, ho⟩ := advance_go_sound (applyChanges := applyChanges) hp hdue hpick hpickO hpickN hfinish n _ hc₂
          exact ⟨hs, ho.afterRefusal hout₂⟩
        · exact ⟨hc₂, hout₂⟩
      | poisoned => exact ⟨hc₂, hout₂⟩
    next m w a hpk =>
      dsimp only
      generalize hr : thenCommit p o
        { c with armed := c.armed.filter (·.1 != m), now := if c.now < w then w else c.now }
        a (thenArgsOf p m) [] [] (armedReply c.armed m) = r
      obtain ⟨c₂, out₂⟩ := r
      -- Something is armed, so the slots are present (a refused boot's
      -- configuration has nothing armed).
      have hpres := hc.present.resolve_right fun ⟨_, _, ha, _⟩ => (hpick c m w a hpk).2 ha
      have hc₁ := hc.withArmed hpres (c.armed.filter (·.1 != m)) (if c.now < w then w else c.now)
      obtain ⟨hc₂, hout₂⟩ := thenCommit_sound hp hc₁ hpres (hpick c m w a hpk).1 hr
      cases out₂ with
      | ok => exact advance_go_sound hp hdue hpick hpickO hpickN hfinish n c₂ hc₂
      | refused =>
        dsimp only [resumeRefused]
        split
        · obtain ⟨hs, ho⟩ := advance_go_sound (applyChanges := applyChanges) hp hdue hpick hpickO hpickN hfinish n _ hc₂.armNexts
          exact ⟨hs, ho.afterRefusal hout₂⟩
        · exact ⟨hc₂.armNexts, hout₂⟩
      | poisoned => exact ⟨hc₂.armNexts, hout₂⟩
    next i w a hpk =>
      dsimp only
      generalize hr : ownedThen p o
        { c with sendRows := disarm c.sendRows i, now := if c.now < w then w else c.now }
        i a (ownedReply c.sendRows i) = r
      obtain ⟨c₂, out₂⟩ := r
      have hpres := hc.present.resolve_right fun ⟨_, _, _, _, _, hs⟩ => (hpickO c i w a hpk).2 hs
      have hc₁ := hc.withSendRows hpres (disarm c.sendRows i) (if c.now < w then w else c.now)
      obtain ⟨hc₂, hout₂⟩ := ownedThen_sound hp hc₁ hpres (hpickO c i w a hpk).1 hr
      cases out₂ with
      | ok => exact advance_go_sound hp hdue hpick hpickO hpickN hfinish n c₂ hc₂
      | refused =>
        dsimp only [resumeRefused]
        split
        · obtain ⟨hs, ho⟩ := advance_go_sound (applyChanges := applyChanges) hp hdue hpick hpickO hpickN hfinish n _ hc₂.armNexts
          exact ⟨hs, ho.afterRefusal hout₂⟩
        · exact ⟨hc₂.armNexts, hout₂⟩
      | poisoned => exact ⟨hc₂.armNexts, hout₂⟩
    split
    · obtain ⟨h1, h2⟩ := hfinish c hc; rw [h2]; exact ⟨h1, trivial⟩
    next tm i hd =>
    split
    · exact ⟨hc, trivial⟩
    have htm := hdue c tm i hd
    have hpres := hc.present.resolve_right fun ⟨_, ht, _⟩ => by simp [ht] at htm
    obtain ⟨⟨a, ha⟩, hgk⟩ := hc.timers tm htm
    have hset : TimersOK p (c.timers.set i tm.fired) := fun y hy => by
      rcases List.mem_or_eq_of_mem_set hy with hy | rfl
      · exact hc.timers y hy
      · obtain ⟨ha', hg', hk', ho', hd'⟩ := tm.fired_fields
        exact ⟨by rw [ha']; exact ⟨a, ha⟩, by rw [hg', hk', ho', hd']; exact hgk⟩
    dsimp only
    generalize hr : timerCommit p o { c with timers := c.timers.set i tm.fired, now := if tm.change && tm.next < c.now then c.now else tm.next } tm = r
    obtain ⟨c₂, out₂⟩ := r
    have hc₁ := hc.withTimers hpres hset (if tm.change && tm.next < c.now then c.now else tm.next)
    obtain ⟨hc₂, hout₂⟩ := timerCommit_sound hp hc₁ hpres ⟨a, ha⟩ hr
    cases out₂ with
    | ok =>
      dsimp only
      split
      · exact ⟨hc₂, trivial⟩
      · exact advance_go_sound hp hdue hpick hpickO hpickN hfinish n c₂ hc₂
    | refused =>
      dsimp only [resumeRefused]
      split
      · obtain ⟨hs, ho⟩ := advance_go_sound (applyChanges := applyChanges) hp hdue hpick hpickO hpickN hfinish n _ hc₂
        exact ⟨hs, ho.afterRefusal hout₂⟩
      · exact ⟨hc₂, hout₂⟩
    | poisoned => exact ⟨hc₂, hout₂⟩

/-- **Moving the clock is safe.** -/
theorem advance_sound {p : Program} (hp : WellTyped p) {o c t applyChanges c' out}
    (hc : ConfigOK p c) (h : advance p o c t applyChanges = (c', out)) : ConfigOK p c' ∧ OutcomeOK out := by
  simp only [advance] at h
  split at h
  · simp only [Prod.mk.injEq] at h; obtain ⟨rfl, rfl⟩ := h; exact ⟨hc, trivial⟩
  obtain ⟨rfl, rfl⟩ : c' = _ ∧ out = _ := ⟨congrArg Prod.fst h.symm, congrArg Prod.snd h.symm⟩
  refine advance_go_sound hp ?_ ?_ ?_ ?_ ?_ _ c hc
  · intro c tm i hd
    rcases foldl_pick (by
        intro b x
        obtain ⟨xt, xi⟩ := x
        dsimp only
        split <;> (try split) <;> (try split) <;> simp) hd with h | h
    · cases h
    · exact List.mem_zipIdx h |>.2.2 ▸ List.getElem_mem _
  · intro c m w a hp
    refine ⟨clockPick_then hp, fun he => ?_⟩
    unfold clockPick at hp
    have hth : ∀ {tm}, thenPick p c t tm = .some (.andThen m w a) → False := fun h => by
      unfold thenPick at h; rw [he, dueThen_nil] at h
      split at h <;> (repeat' split at h) <;> first | contradiction | cases h | simp_all
    split at hp
    · split at hp
      · cases hp
      · exact hth hp
    · exact hth hp
  · intro c i w a hp
    refine ⟨clockPick_owned hp, fun he => ?_⟩
    unfold clockPick at hp
    have hth : ∀ {tm}, thenPick p c t tm = .some (.owned i w a) → False := fun h => by
      unfold thenPick at h; rw [he, dueOwned_nil] at h
      split at h <;> (repeat' split at h) <;> first | contradiction | cases h | simp_all
    split at hp
    · split at hp
      · cases hp
      · exact hth hp
    · exact hth hp
  · intro c m w hp
    refine ⟨clockPick_next hp, fun he => ?_⟩
    unfold clockPick at hp
    rw [he, dueNext_nil] at hp
    exact thenPick_next hp
  · intro c hc
    exact ⟨hc.withNow _, rfl⟩

/-! ## Boot -/

theorem initSlots_present {p : Program} {o : Oracle} {s} (h : initSlots p o = .ok s) : SlotsPresent p s := by
  simp only [initSlots, Except.bind_ok_iff, Except.pure_ok_iff] at h
  obtain ⟨s0, hs0, rfl⟩ := h
  have hI := foldlM_inv_rest
    (fun rest (slots : List (String × Value)) => ∀ st ∈ p.states, st.owner = .none →
      st.name ∈ slots.map (·.1) ∨ st ∈ rest) ?_ (l := p.states) (b := []) (fun st hst _ => .inr hst) hs0
  · refine ⟨fun st hst ho => ?_, fun m hm => ?_⟩
    · rcases hI st hst ho with h | h
      · simp only [List.map_append, List.mem_append]; exact .inl h
      · cases h
    · simp only [List.map_append, List.mem_append, List.map_map]
      right; exact List.mem_map.mpr ⟨m, hm, rfl⟩
  intro a l b b' hb hf st hst ho
  have keep : ∀ v, b' = b ++ [(a.name, v)] → st.name ∈ b'.map (·.1) ∨ st ∈ l := by
    intro v he; subst he
    rcases hb st hst ho with h | h
    · left; simp [h]
    · simp only [List.mem_cons] at h
      rcases h with rfl | h
      · left; simp
      · exact .inr h
  split at hf
  · next hown =>
    simp only [Except.pure_ok_iff] at hf; subst hf
    rcases hb st hst ho with h | h
    · exact .inl h
    · simp only [List.mem_cons] at h
      rcases h with rfl | h
      · simp [ho] at hown
      · exact .inr h
  split at hf
  · simp only [Except.pure_ok_iff] at hf; exact keep _ hf.symm
  split at hf
  · split at hf
    · simp only [Except.pure_ok_iff] at hf; exact keep _ hf.symm
    · simp [throw, throwThe, MonadExceptOf.throw] at hf
  simp only [Except.bind_ok_iff] at hf
  obtain ⟨v, -, hf⟩ := hf
  split at hf
  · obtain ⟨_, h', _⟩ := Except.bind_ok_iff.mp hf; cases h'
  · simp only [Except.pure_ok_iff] at hf; exact keep _ hf.symm

theorem lateSlots_keys {p : Program} {st slots slots'} (h : lateSlots p st slots = .ok slots') :
    slots'.map (·.1) = slots.map (·.1) := by
  refine foldlM_inv (fun s : List (String × Value) => s.map (·.1) = slots.map (·.1)) ?_ rfl h
  intro b a b' _ hb hf
  simp only at hf
  split at hf
  · simp only [Except.pure_ok_iff] at hf; exact hf ▸ hb
  simp only [Except.bind_ok_iff] at hf
  obtain ⟨w, -, hf⟩ := hf
  split at hf
  · simp at hf
  simp only [Except.pure_ok_iff] at hf
  subst hf
  rw [setSlot_keys]; exact hb

/-- **Boot lands in a well-typed configuration** (the empty one, when it is
refused). -/
theorem boot_configOK {p : Program} (hp : WellTyped p) (o : Oracle) : ConfigOK p (boot p o).1 := by
  have N := Names.of hp.names
  have hs := boot_slotsOK (o := o) hp.slotTyped
  generalize hb : boot p o = r at hs ⊢
  obtain ⟨c, out⟩ := r
  simp only at hs ⊢
  unfold boot at hb
  have empty : ∀ {e}, (Config.empty, Outcome.refused e) = (c, out) → ConfigOK p c := fun h => by
    simp only [Prod.mk.injEq] at h; rw [← h.1]; exact ConfigOK.empty
  split at hb
  · exact empty hb
  next slots₀ hi =>
  split at hb
  · exact empty hb
  next timers ht =>
  split at hb
  · exact empty hb
  next st hst =>
  split at hb
  · exact empty hb
  next slots hl =>
  have hpres : SlotsPresent p slots := (initSlots_present hi).of_keys (lateSlots_keys hl)
  have hsettled := settle_settledOK N.resources SettledOK.empty hst
  have hcomp := settle_complete hst
  have htimers₀ : TimersOK p timers := by
    intro tm htm
    obtain ⟨t, htk, ha, hg, hk, ho, hd⟩ := startTimers_tasks ht tm htm
    refine ⟨by rw [ha]; exact (hp.taskActions t htk).imp fun _ h => h.1, fun ho' => ?_⟩
    rw [ho] at ho'
    exact ⟨by rw [hg, hk]; exact hp.taskGates t htk ho',
      fun d hde => by rw [hd d hde]; exact hp.tasks t htk ho'⟩
  split at hb
  · exact empty hb
  next st₂ hst₂ =>
  have hst₂' : SettledOK p st₂ ∧ Complete p st₂ := by
    split at hst₂
    · exact ⟨settle_settledOK N.resources hsettled hst₂, settle_complete hst₂⟩
    · cases hst₂; exact ⟨hsettled, hcomp⟩
  clear hsettled hcomp
  obtain ⟨hsettled, hcomp⟩ := hst₂'
  split at hb
  · exact empty hb
  next timers' ht' =>
  have htimers : TimersOK p timers' := htimers₀.gateStep ht'
  dsimp only at hb
  split at hb
  · next view live hr =>
    split at hb
    · exact empty hb
    next timers'' ht'' =>
    have htimers := htimers.gateStep ht''
    simp only [Prod.mk.injEq] at hb
    obtain ⟨rfl, -⟩ := hb
    have hrender := renderTabs_good hp (E := Legit) (fun _ h _ => h) fuel
      (cx := { env := { prog := p, slots, derives := st₂.derives, resources := st₂.resources, now := 0, idle := st₂.idle },
               store := [], tabs := renderTabContext o [], oracle := o })
      ⟨rfl, hs, hpres, RowsOK.nil, hsettled.1, hsettled.2⟩ (.inr trivial) StoreOK.nil
    rw [hr] at hrender
    exact ⟨hs, .inl ⟨hpres, hcomp⟩, hsettled, hrender.2, hrender.1, htimers⟩
  · exact empty hb

/-! ## Runs -/

/-- **Every reachable configuration of a well-typed program is
well typed**: root slots present and of their types, settled derives and
resources of theirs, live rows' slots of theirs, rendered handlers naming
existing actions with typed arguments, and timers running existing actions. -/
theorem reachable_configOK {p : Program} (hp : WellTyped p) {c : Config} (h : Reachable p c) :
    ConfigOK p c := by
  induction h with
  | boot o => exact boot_configOK hp o
  | step o ev _ ih =>
    cases ev with
    | dispatch target event payload =>
      exact (dispatch_sound (o := o) (target := target) (event := event) (payload := payload) hp ih rfl).1
    | advance t applyChanges => exact (advance_sound (o := o) (t := t) (applyChanges := applyChanges) hp ih rfl).1

/-- **Every step is safe.** From a well-typed configuration, an event
(`dispatch` or `advance`, whatever the oracle answers) lands in a
well-typed configuration, and either commits or refuses or poisons for a
`Legitimate` reason. -/
theorem step_sound {p : Program} (hp : WellTyped p) {c : Config} (hc : ConfigOK p c) (o : Oracle)
    (ev : Event) : ConfigOK p (ev.step p o c).1 ∧ OutcomeOK (ev.step p o c).2 := by
  cases ev with
  | dispatch target event payload => exact dispatch_sound hp hc rfl
  | advance t applyChanges => exact advance_sound hp hc rfl

end Contract
