/-
Settlement preserves typing: `settle` returns derives and resources of
their declared types, or refuses — never a type error or an unbound name.
-/
import Contract.EnvSound

namespace Contract

/-- An oracle answers or refuses. -/
theorem ask_legit (o : Oracle) (src : String) (args : List Value) (r : String) :
    GoodW Strict (fun _ => True) (o.ask src args r) := by
  unfold Oracle.ask
  split
  · exact ⟨trivial, by simp⟩
  · split
    · trivial
    · split
      · trivial
      · split
        · exact ⟨trivial, by simp⟩
        · split
          · exact ⟨trivial, by simp⟩
          · split
            · exact ⟨trivial, by simp⟩
            · exact ⟨trivial, by simp⟩

/-- What settlement's evaluations need: derives are typed in `settleScope`,
active root resources in `resourceScope`, and an environment of the slots
and any well-typed settled values satisfies `EnvOK` for each scope used. -/
structure SettleHyps (p : Program) (slots : List (String × Value)) (now : F64) (lateReady : Bool) : Prop where
  prog : ProgOK p
  derives : ∀ d ∈ p.derives, ∃ t, HasTy p (settleScope p) [] d.body t ∧ t.le d.ty = true
  resources : ∀ r ∈ p.resources, r.owner = .none → (lateReady = true ∨ r.late = false) →
    ∃ ts, ResTy p (resourceScope p r) r ts
  eachRoot : ∀ r ∈ p.resources, r.each.isSome = true → r.owner = .none ∧ r.late = false
  gates : ∀ r ∈ p.resources, r.owner = .none → (lateReady = true ∨ r.late = false) →
    ∀ g, r.gate = .some g → ∃ u, HasTy p (resourceScope p r) [] g u
  envEarly : ∀ st : Settled, SettledOK p st →
    EnvOK p (settleScope p) { prog := p, slots, derives := st.derives, resources := st.resources, now, idle := st.idle }
  envLate : lateReady = true → ∀ st : Settled, SettledOK p st →
    EnvOK p (lateSettleScope p) { prog := p, slots, derives := st.derives, resources := st.resources, now, idle := st.idle }

theorem SettleHyps.envFor {p slots now lateReady} (HH : SettleHyps p slots now lateReady)
    {r : ResourceDecl} (hl : lateReady = true ∨ r.late = false) {st : Settled} (hs : SettledOK p st) :
    EnvOK p (resourceScope p r) { prog := p, slots, derives := st.derives, resources := st.resources, now, idle := st.idle } := by
  unfold resourceScope
  split
  · next hrl => exact HH.envLate (hl.resolve_right (by simp [hrl])) st hs
  · exact HH.envEarly st hs

theorem SettledOK.addDerive {p : Program} {st : Settled} {d : DeriveDecl} {v : Value} (h : SettledOK p st)
    (hd : d ∈ p.derives) (hv : conforms p v d.ty = true) :
    SettledOK p { st with derives := st.derives ++ [(d.name, v)] } := by
  refine ⟨fun x w hx => ?_, h.2⟩
  rcases List.mem_append.mp hx with hx | hx
  · exact h.1 x w hx
  · simp only [List.mem_singleton, Prod.mk.injEq] at hx
    obtain ⟨rfl, rfl⟩ := hx
    exact ⟨d, hd, rfl, hv⟩

theorem SettledOK.addResource {p : Program} {st : Settled} {r : ResourceDecl} {v : Value} {a}
    (h : SettledOK p st) (hr : r ∈ p.resources) (hv : conforms p v r.ty = true) :
    SettledOK p { st with resources := st.resources ++ [(r.name, v)], args := a } := by
  refine ⟨h.1, fun x w hx => ?_⟩
  rcases List.mem_append.mp hx with hx | hx
  · exact h.2 x w hx
  · simp only [List.mem_singleton, Prod.mk.injEq] at hx
    obtain ⟨rfl, rfl⟩ := hx
    exact ⟨r, hr, rfl, hv⟩

theorem SettledOK.addIdle {p : Program} {st : Settled} {r : ResourceDecl} {v : Value} {a ph}
    (h : SettledOK p st) (hr : r ∈ p.resources) (hv : conforms p v r.ty = true) :
    SettledOK p { st with resources := st.resources ++ [(r.name, v)], idle := a, placeholders := ph } :=
  h.addResource (a := st.args) hr hv

/-- A resource's `when` holds, does not, or fails only legitimately. -/
theorem gateOpen_good {p : Program} {G : Scope} {env : Env} {r : ResourceDecl}
    (hp : ProgOK p) (henv : EnvOK p G env) (hg : ∀ g, r.gate = .some g → ∃ u, HasTy p G [] g u) :
    GoodR (fun _ => True) (gateOpen env r) := by
  unfold gateOpen
  split
  · trivial
  · next g hgate =>
    obtain ⟨u, hu⟩ := hg g hgate
    refine GoodR.bind ((eval_sound_ty (n := fuel) hp henv LocalsOK.nil hu).mono fun _ _ => trivial)
      fun v _ => ?_
    split <;> trivial

/-- A row key is a key or a refusal. -/
theorem rowKey_legit (v : Value) : GoodR (fun _ => True) (rowKey v) := by
  cases v <;> simp only [rowKey] <;> (try split) <;> simp [GoodR, Legit]

/-- A resource over a list's elements (LLP 1017.000 P4c, amended
2026-11-04), its key and arguments typed with the element bound at `te`:
each step fails only legitimately. -/
theorem settleEachGo_good {p : Program} {o : Oracle} {env : Env} {r : ResourceDecl}
    {e : ResourceEach} {prev : List Value} {forced : Bool} {G : Scope} {te : Ty} {ts : List Ty}
    (hp : ProgOK p) (henv : EnvOK p G env) (hargs : ListTy p G [(e.item, te)] r.args ts)
    (hkey : ∀ k, e.key = .some k → ∃ u, HasTy p G [(e.item, te)] k u) :
    ∀ (xs out held : List Value), ValTys p xs te →
      GoodR (fun _ => True) (settleEachGo p o env r e prev forced xs out held)
  | [], out, held, _ => by simp [settleEachGo, GoodR]
  | x :: xs, out, held, hxs => by
    simp only [ValTys] at hxs
    have hl : LocalsOK p [(e.item, te)] [(e.item, x)] := LocalsOK.nil.cons hxs.1
    rw [settleEachGo]
    have hk : GoodR (fun _ => True) (eachKey env e x) := by
      unfold eachKey
      split
      · next k hk =>
        obtain ⟨u, hu⟩ := hkey k hk
        exact (eval_sound_ty (n := fuel) hp henv hl hu).mono fun _ _ => trivial
      · trivial
    refine GoodR.bind hk fun v _ => GoodR.bind (rowKey_legit v) fun k _ => ?_
    split
    · exact settleEachGo_good hp henv hargs hkey xs _ _ hxs.2
    · refine GoodR.bind ((evalList_sound_ty (n := fuel) hp henv hl hargs).mono fun _ _ => trivial)
        fun args _ => GoodR.bind (P := fun _ => True) ?_ fun w _ => settleEachGo_good hp henv hargs hkey xs _ _ hxs.2
      unfold eachAnswer
      split
      · trivial
      · exact GoodR.of_goodW ((ask_legit o r.source args r.name).mono (fun _ h => h.1) fun _ h => h)

theorem settleEach_good {p : Program} {o : Oracle} {env : Env} {r : ResourceDecl}
    {e : ResourceEach} {prev : List Value} {forced : Bool} {G : Scope}
    (hp : ProgOK p) (henv : EnvOK p G env) (hty : ResTy p G r ts) (he : r.each = .some e) :
    GoodR (fun _ => True) (settleEach p o env r e prev forced) := by
  simp only [ResTy, he] at hty
  obtain ⟨te, hlist, hargs, hkey⟩ := hty
  unfold settleEach
  refine GoodR.bind (eval_sound_ty (n := fuel) hp henv LocalsOK.nil hlist) fun v hv => ?_
  split
  · next xs => exact settleEachGo_good hp henv hargs hkey xs [] [] hv
  · trivial

theorem settle_pass_good {p : Program} {o : Oracle} {slots now prev force lateReady} {H : Prop}
    (hN : distinct (p.resources.map (·.name)) = true)
    (hH : H → SettleHyps p slots now lateReady) (hprev : SettledOK p prev) :
    ∀ n st, SettledOK p st →
      GoodW (fun e => (H → Legit e) ∧ e ≠ .pending) (SettledOK p) (settle.pass p o slots now prev force lateReady n st)
  | 0, _, _ => by simp [settle.pass, GoodW, Legit]
  | n + 1, st, hst => by
    rw [settle.pass]
    refine GoodW.bind (forIn_goodW (fun s : Settled × Bool × Bool => SettledOK p s.1) _ _ _ hst ?_)
      fun s hs => ?_
    · intro d hd s hs
      dsimp only
      split
      · exact hs
      split
      · next v hv =>
        split
        · simp only [bind, Except.bind, throw, throwThe, MonadExceptOf.throw, GoodW]
          refine ⟨fun hHy => ?_, by unfold unfit; split <;> simp⟩
          have HH := hH hHy
          obtain ⟨t, ht, hle⟩ := HH.derives d hd
          have := eval_sound_ty (n := fuel) HH.prog (HH.envEarly s.1 hs) LocalsOK.nil ht
          rw [hv] at this
          simp only [GoodR] at this
          rw [unfit_typed (typed_of_valTy v (ValTy.mono this hle))]
          trivial
        · next hc => exact hs.addDerive hd (by simpa using hc)
      · exact hs
      · next e hne he =>
        simp only [bind, Except.bind, throw, throwThe, MonadExceptOf.throw, GoodW]
        refine ⟨fun hHy => ?_, hne⟩
        have HH := hH hHy
        obtain ⟨t, ht, -⟩ := HH.derives d hd
        have := eval_sound_ty (n := fuel) HH.prog (HH.envEarly s.1 hs) LocalsOK.nil ht
        rw [he] at this
        exact this
    refine GoodW.bind (forIn_goodW (fun s : Settled × Bool × Bool => SettledOK p s.1) _ _ _ hs ?_)
      fun s hs => ?_
    · intro r hr s hs
      dsimp only
      split
      · exact hs
      split
      · next e heach =>
        split
        · next vs held hok =>
          split
          · simp [bind, Except.bind, throw, throwThe, MonadExceptOf.throw, GoodW, Legit]
          · next hc => exact hs.addResource hr (by simpa using hc)
        · exact hs
        · next err hne herr =>
          simp only [bind, Except.bind, throw, throwThe, MonadExceptOf.throw, GoodW]
          refine ⟨fun hHy => ?_, hne⟩
          have HH := hH hHy
          obtain ⟨hown, hrl⟩ := HH.eachRoot r hr (by simp [heach])
          obtain ⟨ts, ht⟩ := HH.resources r hr hown (.inr hrl)
          have := settleEach_good (o := o) (prev := ((prev.args.find? (·.1 == r.name)).map (·.2)).getD [])
            (forced := force.contains r.name) HH.prog (HH.envFor (.inr hrl) hs) ht heach
          rw [herr] at this
          exact this
      rename_i heach
      split
      · exact hs
      · next e hne he =>
        simp only [bind, Except.bind, throw, throwThe, MonadExceptOf.throw, GoodW]
        refine ⟨fun hHy => ?_, hne⟩
        have HH := hH hHy
        split at he
        · cases he
        · next hskip =>
          have hown : r.owner = .none := by cases ho : r.owner <;> simp_all
          have hl : lateReady = true ∨ r.late = false := by cases lateReady <;> cases hrl : r.late <;> simp_all
          have := gateOpen_good (r := r) HH.prog (HH.envFor hl hs) (HH.gates r hr hown hl)
          rw [he] at this
          exact this
      · split
        · exact hs
        · split
          · simp [bind, Except.bind, throw, throwThe, MonadExceptOf.throw, GoodW, Legit]
          · next hc => exact hs.addIdle hr (by simpa using hc)
      next hgate =>
      split
      · next args hargs =>
        split
        · next k hk =>
          obtain ⟨v, held⟩ := k
          have hv : lookup r.name prev.resources = .some v := by
            split at hk
            · split at hk
              · cases hk; assumption
              · cases hk
            · cases hk
          obtain ⟨r', hr', hn, hc⟩ := hprev.2 _ _ (lookup_mem hv)
          have := distinct_eq hN hr' hr hn; subst this
          exact hs.addResource hr' hc
        · refine GoodW.bind ((ask_legit o r.source args r.name).mono
            (fun e he => ⟨fun _ => he.1, he.2⟩) (fun _ h => h)) fun v _ => ?_
          split
          · simp [bind, Except.bind, throw, throwThe, MonadExceptOf.throw, GoodW, Legit]
          · next hc => exact hs.addResource hr (by simpa using hc)
      · exact hs
      · next e hne he =>
        simp only [bind, Except.bind, throw, throwThe, MonadExceptOf.throw, GoodW]
        refine ⟨fun hHy => ?_, hne⟩
        have HH := hH hHy
        have hskip : (r.owner.isSome || (r.late && !lateReady)) = false := by
          cases hcond : (r.owner.isSome || (r.late && !lateReady))
          · rfl
          · simp [hcond] at hgate
        have hown : r.owner = .none := by cases ho : r.owner <;> simp_all
        have hl : lateReady = true ∨ r.late = false := by cases lateReady <;> cases hrl : r.late <;> simp_all
        obtain ⟨ts, ht⟩ := HH.resources r hr hown hl
        simp only [ResTy, heach] at ht
        have := evalList_sound_ty (n := fuel) HH.prog (HH.envFor hl hs) LocalsOK.nil ht
        rw [he] at this
        exact this
    dsimp only
    split
    · exact hs
    split
    · simp [bind, Except.bind, throw, throwThe, MonadExceptOf.throw, GoodW, Legit]
    · exact settle_pass_good hN hH hprev n _ hs

/-- **Settlement preserves typing.** From well-typed previous values,
`settle` returns derives and resources that are declared ones holding
values of their declared types (`SettledOK`, which needs no hypothesis:
the runtime checks every value it settles); and when the slots are well
typed for the scope the derives and resources are typed in (`SettleHyps`),
it fails only legitimately: never a type error, never an unbound name. -/
theorem settle_good {p : Program} {o : Oracle} {slots now prev force lateReady} {H : Prop}
    (hN : distinct (p.resources.map (·.name)) = true)
    (hH : H → SettleHyps p slots now lateReady) (hprev : SettledOK p prev) :
    GoodW (fun e => (H → Legit e) ∧ e ≠ .pending) (SettledOK p) (settle p o slots now prev force lateReady) :=
  settle_pass_good hN hH hprev _ _ SettledOK.empty

theorem settle_settledOK {p : Program} {o : Oracle} {slots now prev force lateReady st}
    (hN : distinct (p.resources.map (·.name)) = true) (hprev : SettledOK p prev)
    (h : settle p o slots now prev force lateReady = .ok st) : SettledOK p st := by
  have := settle_good (o := o) (slots := slots) (now := now) (force := force) (lateReady := lateReady)
    (H := False) hN (fun h => h.elim) hprev
  rw [h] at this; exact this

theorem settle_legit {p : Program} {o : Oracle} {slots now prev force lateReady}
    (hN : distinct (p.resources.map (·.name)) = true) (hH : SettleHyps p slots now lateReady) (hprev : SettledOK p prev) :
    GoodR (SettledOK p) (settle p o slots now prev force lateReady) :=
  GoodR.of_goodW ((settle_good (H := True) hN (fun _ => hH) hprev).mono (fun _ h => h.1 trivial) (fun _ h => h))

/-- Settlement fails only legitimately and never `pending` (it waits on
those). -/
theorem settle_strict {p : Program} {o : Oracle} {slots now prev force lateReady}
    (hN : distinct (p.resources.map (·.name)) = true) (hH : SettleHyps p slots now lateReady) (hprev : SettledOK p prev) :
    GoodW Strict (SettledOK p) (settle p o slots now prev force lateReady) :=
  (settle_good (H := True) hN (fun _ => hH) hprev).mono (fun _ h => ⟨h.1 trivial, h.2⟩) (fun _ h => h)

end Contract
