/-
Translation validation of the real compiler: the Lean half of
`difftest lowering`.

For a program, the Rust compiler's plan supplies the bytecode of every
derive, root slot initializer, resource argument and action, with what
decoding needs (`Vm.Pool`) and where it put each declaration. Here each
body is decoded and run on the VM model against the configurations the
semantics reaches (boot, then after each event of the script), and its
result compared with `eval` (or, for an action, `exec`'s effects) in the
same configuration; and the body `Contract.Lower` compiles from the
semantics' own syntax is compared with the decoded one, instruction for
instruction.
-/
import Contract.Lower
import Contract.VmRows
import Contract.Observe
import Contract.OracleText

namespace Contract.LowerCheck

open Vm Lower

inductive Kind where
  | derive
  | slot
  | resource (arg : Nat)
  | action
  deriving Inhabited, BEq

def Kind.text : Kind → String
  | .derive => "derive"
  | .slot => "slot"
  | .resource k => s!"resource-arg{k}"
  | .action => "action"

/-- One body of the plan. -/
structure Body where
  kind : Kind
  name : String
  /-- The code, as hex. -/
  bytes : String
  /-- An action's `writes`. -/
  writes : List Nat := []
  /-- The checked substitution behind an executable instance row. -/
  source : Option Expr := none
  executable : Bool := false
  /-- The plan region and arm that own an executable row. -/
  owner : Option (Nat × Nat) := none
  /-- The corresponding source region tag and arm. -/
  sourceOwner : Option (Nat × Nat) := none
  /-- The row's derive-table index. -/
  row : Option Nat := none
  /-- Captured prefix arguments of a lifted child action, evaluated in `sourceOwner`. -/
  captures : List Expr := []
  deriving Inhabited

/-- What the difftest reads from the plan. -/
structure PlanInfo where
  strings : Array String := #[]
  types : Array (String × Nat) := #[]
  /-- Every slot: its name and owning plan region, if any. -/
  slots : List (String × Option Nat) := []
  derives : List String := []
  /-- Executable body bytes and owning region, indexed by the derive table. -/
  executables : List (Option (String × Option Nat)) := []
  /-- Source region tags to plan region indices. -/
  regions : List (Nat × Nat) := []
  /-- Whether the plan being checked has the region roster this mapping describes. -/
  regionRosterMatches : Bool := true
  /-- Every resource: its name and owning plan region and arm, if any. -/
  resources : List (String × Option (Nat × Nat)) := []
  /-- Every mutation: its name and slot. -/
  mutations : List (String × Nat) := []
  /-- Shared function bodies (`fns` table): `(arity, value, hex body)`. -/
  fns : List (Nat × Bool × String) := []
  bodies : List Body := []
  deriving Inhabited

def hexByte (a b : Char) : Option UInt8 := do
  let h ← OracleText.hexVal a
  let l ← OracleText.hexVal b
  pure (UInt8.ofNat (h * 16 + l))

def unhex (s : String) : ByteArray := Id.run do
  let cs := s.toList.toArray
  let mut out := ByteArray.empty
  for i in [0:cs.size / 2] do
    match hexByte cs[2 * i]! cs[2 * i + 1]! with
    | .some b => out := out.push b
    | .none => pure ()
  return out

/-- Values equal bit for bit, records with their shape names. -/
partial def Value.exact : Value → Value → Bool
  | .num a, .num b => Number.canonicalBits a == Number.canonicalBits b
  | .bool a, .bool b => a == b
  | .str a, .str b => a == b
  | .unit, .unit => true
  | .none, .none => true
  | .some a, .some b => Value.exact a b
  | .list xs, .list ys => xs.length == ys.length && (xs.zip ys).all fun (a, b) => Value.exact a b
  | .record s xs, .record t ys =>
    s == t && xs.length == ys.length && (xs.zip ys).all fun (a, b) => Value.exact a b
  | _, _ => false

def indexOf (x : String) (xs : List String) : Option Nat := xs.findIdx? (· == x)

def layout (p : Program) (pi : PlanInfo) : Layout :=
  let slotNames := pi.slots.map (·.1)
  { slots := p.states.filterMap fun s => (indexOf s.name slotNames).map (s.name, ·)
    derives := p.derives.filterMap fun d => (indexOf d.name pi.derives).map (d.name, ·)
    resources := p.resources.filterMap fun r =>
      (indexOf r.name (pi.resources.map (·.1))).map (r.name, ·)
    mutations := p.mutations.filterMap fun m =>
      ((pi.mutations.map (·.1)).findIdx? (· == m.name)).bind fun k =>
        (pi.mutations[k]?).map fun (_, s) => (m.name, s, k) }

/-- The VM's environment in a configuration of the semantics: root slots
and mutations from the configuration, no region instance in force (an
owned slot has none), every derive and resource as settled, nothing in
flight, every resource current unless idle. -/
def vmEnv (p : Program) (pi : PlanInfo) (c : Config) (params : List Value) (writes : List Nat)
    (fns : List Vm.FnRow := []) : Vm.Env :=
  { slots := pi.slots.map fun (n, owned) =>
      if owned.isSome then Option.none
      else if isRootState p n then lookup n c.slots else Option.some .unit
    owned := pi.slots.map (·.2.isSome)
    derives := pi.derives.map (lookup · c.settled.derives)
    resources := pi.resources.map fun (name, _) => lookup name c.settled.resources
    currentResources := pi.resources.map fun (name, _) => !(c.settled.idle.contains name)
    params, now := c.now, writable := writes
    mutationSlots := pi.mutations.map (·.2), routes := p.routes, web := p.web,
    strings := p.strings, fns }

def semEnv (p : Program) (c : Config) : Contract.Env :=
  { prog := p, slots := c.slots, derives := c.settled.derives,
    resources := c.settled.resources, now := c.now, idle := c.settled.idle }

/-- The VM environment at a rendered instance. A child's resources live in
its recorded rows rather than the root settlement, just as its slots do. -/
def vmEnvAt (p : Program) (pi : PlanInfo) (c : Config) (rows : List RowId)
    (params : List Value) (writes : List Nat) (fns : List Vm.FnRow := []) : Vm.Env :=
  let root := vmEnv p pi c params writes fns
  let rowValues := rowSlots c.store rows
  { root with
    resources := (pi.resources.zip root.resources).map fun ((name, _), value) =>
      if isOwned p name then lookup name rowValues else value
    currentResources := (pi.resources.zip root.currentResources).map fun ((name, _), current) =>
      if isOwned p name then
        (lookup name rowValues).isSome && (lookup (ownedArgs name) rowValues).isSome
      else current }

/-- One live source instance, with the corresponding plan frames. The
root is the one context whose owner and id are absent. -/
structure InstanceContext where
  owner : Option (Nat × Nat) := none
  id : Option RowId := none
  locals : Locals := []
  rows : List RowId := []
  regions : List (Option Nat) := []
  arms : List (Option Nat) := []
  frames : List Vm.Frame := []
  stores : List (List (Nat × Value)) := []
  deriving Inhabited

def planRegion (pi : PlanInfo) (tag : Nat) : Option Nat :=
  (pi.regions.find? (·.1 == tag)).map (·.2)

def instanceStore (pi : PlanInfo) (slots : List (String × Value)) : List (Nat × Value) :=
  slots.filterMap fun (name, value) =>
    (indexOf name (pi.slots.map (·.1))).map fun i => (i, value)

def sameRowId (a b : RowId) : Bool :=
  a.length == b.length && (a.zip b).all fun ((t, k, d), (t', k', d')) =>
    t == t' && d == d' && Value.same k k'

def isMarkerId (p : Program) (id : RowId) : Bool :=
  id.getLast?.any fun (tag, _, _) => tag == instanceMarkerTag p

def renderedArm (key : Value) : Result Nat :=
  if Value.same key (.num 0) then pure 0
  else if Value.same key (.num 1) then pure 1
  else throw (.refused "a rendered arm has an invalid identity")

def enterRecorded (pi : PlanInfo) (cx : InstanceContext) (id : RowId)
    (slots : List (String × Value)) (owner : Nat × Nat) (locals : Locals)
    (frame : Vm.Frame) : InstanceContext :=
  match planRegion pi owner.1 with
  | some region =>
    ⟨some owner, some id, locals, id :: cx.rows, some region :: cx.regions,
      some owner.2 :: cx.arms, frame :: cx.frames, instanceStore pi slots :: cx.stores⟩
  | none =>
    -- A lowering rewrite may replace the source region with one expression.
    -- Keep its source identity for descendant row ids, but add no plan frame.
    { cx with owner := some owner, id := some id, locals, rows := id :: cx.rows }

/-- Rebuild an instance's frames from the identity and binders the render
recorded, without evaluating the source expressions that selected it. -/
def instanceContext (p : Program) (pi : PlanInfo) (store : RowStore)
    (id : RowId) : Result InstanceContext := do
  let mut cx : InstanceContext := {}
  for n in [0:id.length] do
    let path := id.take (n + 1)
    let slots ← (store.find path).elim
      (.error (.refused "a live instance has no recorded ancestor")) .ok
    let (tag, key, _) ← path.getLast?.elim
      (.error (.refused "a live instance has an empty identity")) .ok
    let binding ← (findRegion tag p.view).elim
      (.error (.refused "a live instance has no source region")) .ok
    match binding with
    | .when =>
      let arm ← renderedArm key
      cx := enterRecorded pi cx path slots (tag, arm) cx.locals {}
    | .matchN name =>
      let arm ← renderedArm key
      if arm == 0 then
        let value ← (markerValue p store path 2).elim
          (.error (.refused "a rendered match instance has no recorded binding")) .ok
        let locals := (name, value) :: cx.locals
        cx := enterRecorded pi cx path slots (tag, arm) locals { bound := some value }
      else
        cx := enterRecorded pi cx path slots (tag, arm) cx.locals {}
    | .each item index =>
      let value ← (markerValue p store path 0).elim
        (.error (.refused "a rendered each instance has no recorded item")) .ok
      let indexValue ← (markerValue p store path 1).elim
        (.error (.refused "a rendered each instance has no recorded index")) .ok
      let i ← match indexValue with
        | .num number => pure number.toNat
        | _ => throw (.refused "a rendered each instance has an invalid recorded index")
      let locals := (item, value) :: cx.locals
      let locals := index.elim locals fun name => (name, .num (F64.ofNat i)) :: locals
      cx := enterRecorded pi cx path slots (tag, 0) locals
        { item := some value, index := some i }
  pure cx

/-- The root and every region instance the render left live. Marker rows
carry binders and are not themselves instances. -/
def liveContexts (p : Program) (pi : PlanInfo) (store : RowStore) : Result (List InstanceContext) := do
  let root : InstanceContext := {}
  let ids := store.filterMap fun (id, _) => if isMarkerId p id then none else some id
  pure (root :: (← ids.mapM (instanceContext p pi store)))

def isReaderOf (owner reader : InstanceContext) : Bool :=
  match owner.id with
  | none => true
  | some id => reader.rows.any (sameRowId id)

/-- The row call and every frame read expressible by view bytecode. Each is a
separate run, so validation does not charge a list the application never builds. -/
def readerCalls (row : Nat) (frames : List Vm.Frame) : List (Code × Option Value) :=
  let reads : List (Vm.Instr × Value) := frames.zipIdx.flatMap fun (frame, depth) =>
    (frame.item.map fun v => (Vm.Instr.loadItem depth, v)).toList ++
    (frame.index.map fun i => (Vm.Instr.loadIndex depth, Value.num (F64.ofNat i))).toList ++
    (frame.bound.map fun v => (Vm.Instr.loadBound depth, v)).toList
  ([([.loadDerive row, .ret], none)] ++ reads.map fun (read, value) => ([read, .ret], some value))

/-- An argument of each type, two ways. -/
partial def sample (p : Program) (k : Nat) : Ty → Value
  | .number => .num (if k == 0 then 0 else F64.ofBits 0x4004000000000000) -- 2.5
  | .bool => .bool (k != 0)
  | .string => .str (if k == 0 then "" else "ab")
  | .unit => .unit
  | .option t => if k == 0 then .none else .some (sample p k t)
  | .list t => if k == 0 then .list [] else .list [sample p 0 t, sample p 1 t]
  | .record s =>
    match p.shapes.find? (·.name == s) with
    | .some sh => .record s (sh.fields.map fun f => sample p k f.ty)
    | .none => .unit
  | .unknown => .unit

def showFx (fx : Vm.Effects) : String :=
  let vs (xs : List Value) := ",".intercalate (xs.map Observe.value)
  s!"writes [{", ".intercalate (fx.writes.map fun (j, v) => s!"{j}={Observe.value v}")}] " ++
  s!"rows [{", ".intercalate (fx.rowWrites.map fun (j, v) => s!"{j}={Observe.value v}")}] " ++
  s!"commands [{", ".intercalate (fx.commands.map fun (n, a) => s!"{n}({vs a})")}] " ++
  s!"sends [{", ".intercalate (fx.sends.map fun (m, s, a) => s!"{m}:{s}({vs a})")}] " ++
  s!"refreshes {fx.refreshes}"

def sameFx (a b : Vm.Effects) : Bool :=
  let vals (xs ys : List Value) := xs.length == ys.length && (xs.zip ys).all fun (x, y) => Value.exact x y
  a.writes.length == b.writes.length &&
    (a.writes.zip b.writes).all (fun ((i, v), (j, w)) => i == j && Value.exact v w) &&
  a.rowWrites.length == b.rowWrites.length &&
    (a.rowWrites.zip b.rowWrites).all (fun ((i, v), (j, w)) => i == j && Value.exact v w) &&
  a.commands.length == b.commands.length &&
    (a.commands.zip b.commands).all (fun ((n, xs), (m, ys)) => n == m && vals xs ys) &&
  a.sends.length == b.sends.length &&
    (a.sends.zip b.sends).all (fun ((i, s, xs), (j, t, ys)) => i == j && s == t && vals xs ys) &&
  a.refreshes == b.refreshes

def trapText : Trap → String
  | .call e => "call: " ++ Observe.why e
  | t => reprStr t

structure Tally where
  agree : Nat := 0
  bothFail : Nat := 0
  diverge : Nat := 0
  same : Nat := 0
  differ : Nat := 0
  refused : Nat := 0
  undecoded : Nat := 0

/-- Compare one run of a body with the semantics' answer. -/
def judge (what : String) (vm : Except Trap (Value × Vm.Effects))
    (sem : Except Err (Value × Vm.Effects)) (t : Tally) : Tally × List String :=
  match vm, sem with
  | .ok (v, fx), .ok (w, gx) =>
    if Value.exact v w && sameFx fx gx then ({ t with agree := t.agree + 1 }, [])
    else ({ t with diverge := t.diverge + 1 },
      [s!"DIVERGE {what}: vm {Observe.value v} {showFx fx} / semantics {Observe.value w} {showFx gx}"])
  | .error e, .error e2 =>
    match e with
    | .outOfFuel => ({ t with diverge := t.diverge + 1 }, [s!"DIVERGE {what}: the vm ran out of fuel"])
    | _ => ({ t with bothFail := t.bothFail + 1 }, [s!"BOTH {what}: vm traps {trapText e} / semantics fails: {Observe.why e2}"])
  | .ok (v, fx), .error e =>
    ({ t with diverge := t.diverge + 1 },
      [s!"DIVERGE {what}: vm {Observe.value v} {showFx fx} / semantics fails: {Observe.why e}"])
  | .error e, .ok (w, gx) =>
    ({ t with diverge := t.diverge + 1 },
      [s!"DIVERGE {what}: vm traps {trapText e} / semantics {Observe.value w} {showFx gx}"])

/-- Expand `.callFn` instructions inline (rebasing locals and forward jump/callback
offsets) so `structural` can compare shared `CallFn` code against `Contract.Lower`'s
inline reference. -/
def expandFnCalls (fns : List Vm.FnRow) (code : Code) : Option Code :=
  if !code.any (fun | .callFn _ _ => true | _ => false) then
    .some code
  else
    go (Vm.maxFnDepth + 1) 0 code
where
  go : Nat → Nat → Code → Option Code
    | 0, _, _ => .none
    | fuel + 1, shift, ins => do
      let n := ins.length
      let mut pieces : Array Code := Array.mkEmpty n
      let mut starts : Array Nat := Array.mkEmpty (n + 1)
      let mut total := 0
      for i in ins do
        starts := starts.push total
        let piece ← match i with
          | .callFn fnIdx base =>
            match fns[fnIdx]? with
            | .some row =>
              if !row.value then .none else
              let body := match row.body.reverse with
                | .ret :: rest => rest.reverse
                | _ => row.body
              go fuel (shift + base) body
            | .none => .none
          | .loadLocal k => .some [.loadLocal (shift + k)]
          | other => .some [other]
        total := total + piece.length
        if total > 4096 then .none
        pieces := pieces.push piece
      starts := starts.push total
      let mut out : Array Vm.Instr := Array.mkEmpty total
      for idx in [:n] do
        match ins[idx]? with
        | .some (.jump off) =>
          let tgt ← starts[idx + 1 + off]?
          let next ← starts[idx + 1]?
          out := out.push (.jump (tgt - next))
        | .some (.jumpIfFalse off) =>
          let tgt ← starts[idx + 1 + off]?
          let next ← starts[idx + 1]?
          out := out.push (.jumpIfFalse (tgt - next))
        | .some (.jumpIfNone off) =>
          let tgt ← starts[idx + 1 + off]?
          let next ← starts[idx + 1]?
          out := out.push (.jumpIfNone (tgt - next))
        | .some (.map off) =>
          let tgt ← starts[idx + 1 + off]?
          let next ← starts[idx + 1]?
          out := out.push (.map (tgt - next))
        | .some (.filter off) =>
          let tgt ← starts[idx + 1 + off]?
          let next ← starts[idx + 1]?
          out := out.push (.filter (tgt - next))
        | _ =>
          for instr in pieces[idx]! do
            out := out.push instr
      .some out.toList

/-- The first instruction where two bodies differ. -/
def structural (rust lean : Code) : Option String :=
  let rec go : Nat → Code → Code → Option String
    | _, [], [] => .none
    | i, a :: as, b :: bs => if a == b then go (i + 1) as bs
      else .some s!"at {i}: rust {a.text}, lean {b.text}"
    | i, a :: _, [] => .some s!"at {i}: rust {a.text}, lean ends"
    | i, [], b :: _ => .some s!"at {i}: rust ends, lean {b.text}"
  go 0 rust lean

/-- The semantics' expression a body compiles. -/
def exprOf (p : Program) (b : Body) : Option Expr :=
  match b.kind with
  | .derive => if b.executable then b.source else (p.derives.find? (·.name == b.name)).map (·.body)
  | .slot => (p.states.find? (·.name == b.name)).map (·.init)
  | .resource k => (p.resources.find? (·.name == b.name)).bind (·.args[k]?)
  | .action => .none

def check (p : Program) (o : Oracle) (events : List Observe.ScriptEvent) (pi : PlanInfo)
    (roster : Array (String × Nat)) : List String := Id.run do
  let pool : Pool := { strings := pi.strings, types := pi.types, roster }
  let L := layout p pi
  let executableRows : List (Option VmRows.Row) := pi.executables.map fun row => do
    let (bytes, owner) ← row
    let code ← (decode pool (unhex bytes)).toOption
    pure { code, owner }
  let fnRows : List Vm.FnRow := pi.fns.map fun (arity, value, bytes) =>
    match decode pool (unhex bytes) with
    | .ok body => { arity, value, body }
    | .error _ => { arity, value := false, body := [] }
  let mut t : Tally := {}
  let mut out : Array String := #[]
  if !pi.regionRosterMatches then
    t := { t with diverge := t.diverge + 1 }
    out := out.push "DIVERGE regions: source and plan region rosters differ"
  -- The configurations to check in: boot, and after each event that is not
  -- poisoned. A refused observed step can still have committed the work due
  -- before its event, the event after a refused advance (`dispatchAt`), or
  -- earlier continuations in a landing, so the run goes on from what it returned.
  let (c0, o0) := boot p o
  let mut cfgs : Array Config := #[]
  match o0 with
  | .ok => cfgs := cfgs.push c0
  | _ => out := out.push "# boot refused"
  let mut c := c0
  if !cfgs.isEmpty then
    for e in events do
      let (c', r) := match e.event with
        | .some event => Observe.step p o c event
        | .none => (Observe.land p o c).1
      match r with
      | .ok => cfgs := cfgs.push c'; c := c'
      | .refused _ => cfgs := cfgs.push c'; c := c'
      | .poisoned _ => break
  for b in pi.bodies do
    let what := s!"{b.kind.text} {b.name}"
    match decode pool (unhex b.bytes) with
    | .error why =>
      t := { t with undecoded := t.undecoded + 1 }
      out := out.push s!"UNDECODED {what}: {why}"
    | .ok code =>
      let expectedOwner := b.sourceOwner.bind fun (tag, arm) =>
        (planRegion pi tag).map fun region => (region, arm)
      if b.executable && b.owner != expectedOwner then
        t := { t with diverge := t.diverge + 1 }
        out := out.push s!"DIVERGE {what}: plan owner {repr b.owner}, source owner {repr b.sourceOwner}"
        continue
      -- The compiler of `Contract.Lower` against the Rust compiler's code.
      -- An arm body has source binders that `compileBody`'s root scope does
      -- not contain. Its decoded code is checked contextually below.
      if !(b.executable && b.sourceOwner.isSome) then
        let lean : Except String Code := match b.kind with
          | .action =>
            match p.actions.find? (·.name == b.name) with
            | .some a => compileAction p L a
            | .none => .error "no such action"
          | _ =>
            match exprOf p b with
            | .some e => compileBody p L e
            | .none => .error "no such declaration"
        match lean with
        | .error why =>
          t := { t with refused := t.refused + 1 }
          out := out.push s!"REFUSED {what}: {why}"
        | .ok lc =>
          let compared := (expandFnCalls fnRows code).getD code
          match structural compared lc with
          | .none => t := { t with same := t.same + 1 }
          | .some d =>
            t := { t with differ := t.differ + 1 }
            out := out.push s!"STRUCT {what} {d}"
      if b.executable then
        match b.source, b.row with
        | .some source, .some row =>
          for (cfg, k) in cfgs.toList.zipIdx do
            match liveContexts p pi cfg.store with
            | .error why =>
              t := { t with diverge := t.diverge + 1 }
              out := out.push s!"DIVERGE {what} cfg{k}: instance walk failed: {Observe.why why}"
            | .ok contexts =>
              let owners := contexts.filter (·.owner == b.sourceOwner)
              for (owner, ownerIndex) in owners.zipIdx do
                let env := Env.withOwned { semEnv p cfg with rows := rowSlots cfg.store owner.rows }
                let sem := eval Contract.fuel env false owner.locals source
                for (reader, readerIndex) in (contexts.filter (isReaderOf owner)).zipIdx do
                  let venv := { vmEnvAt p pi cfg reader.rows [] [] fnRows with frames := reader.frames }
                  for ((call, expected), probe) in (readerCalls row reader.frames).zipIdx do
                    let vm := VmRows.run executableRows call venv reader.regions (1 <<< 22)
                      reader.stores (pi.slots.map (·.2)) (pi.resources.map (·.2)) reader.arms
                    let expected := expected.elim sem fun value => pure value
                    let expected := expected.map fun value => (value, ({} : Vm.Effects))
                    let (t', ls') := judge
                      s!"{what} cfg{k} instance{ownerIndex} reader{readerIndex} probe{probe}"
                      vm expected t
                    t := t'
                    out := out ++ ls'.toArray
        | _, _ =>
          t := { t with diverge := t.diverge + 1 }
          out := out.push s!"DIVERGE {what}: executable row has no checked source or table index"
        continue
      -- The decoded code on the VM against the semantics.
      for (cfg, k) in cfgs.toList.zipIdx do
        let env := semEnv p cfg
        match b.kind with
        | .action =>
          match p.actions.find? (·.name == b.name) with
          | .none => pure ()
          | .some a =>
            if b.sourceOwner.isSome || !b.captures.isEmpty then
              match liveContexts p pi cfg.store with
              | .error why =>
                t := { t with diverge := t.diverge + 1 }
                out := out.push s!"DIVERGE {what} cfg{k}: instance walk failed: {Observe.why why}"
              | .ok contexts =>
                let owners := contexts.filter (·.owner == b.sourceOwner)
                for (owner, ownerIndex) in owners.zipIdx do
                  let env := Env.withOwned { semEnv p cfg with rows := rowSlots cfg.store owner.rows }
                  match b.captures.mapM (eval Contract.fuel env false owner.locals) with
                  | .error _ => pure ()
                  | .ok capVals =>
                    let authored := a.params.drop b.captures.length
                    for s in [0, 1] do
                      let args := capVals ++ authored.map fun (_, ty) => sample p s ty
                      let venv := { vmEnvAt p pi cfg owner.rows args b.writes fnRows with frames := owner.frames }
                      let vm := VmRows.run executableRows code venv owner.regions (1 <<< 22)
                        owner.stores (pi.slots.map (·.2)) (pi.resources.map (·.2)) owner.arms
                      let ls : Locals := ((a.params.map (·.1)).zip args).reverse
                      let sem := (exec Contract.fuel env ls a.body {}).map fun fx => (Value.unit, lowerFx L fx)
                      let (t', ls') := judge s!"{what} cfg{k} instance{ownerIndex} args{s}" vm sem t
                      t := t'
                      out := out ++ ls'.toArray
            else
              for s in [0, 1] do
                let args := a.params.map fun (_, ty) => sample p s ty
                -- An action runs in a row instance of every region: each
                -- owned slot holds a value of its type, on both sides.
                let rows := p.states.filterMap fun st =>
                  if st.owner.isSome then Option.some (st.name, sample p s st.ty) else Option.none
                let venv := vmEnv p pi cfg args b.writes fnRows
                let slots := (pi.slots.zip venv.slots).map fun ((n, owned), v) =>
                  if owned.isSome then lookup n rows else v
                let venv := { venv with slots }
                let vm := VmRows.run executableRows code venv
                let ls : Locals := ((a.params.map (·.1)).zip args).reverse
                let sem := (exec Contract.fuel { env with rows } ls a.body {}).map fun fx => (Value.unit, lowerFx L fx)
                let (t', ls') := judge s!"{what} cfg{k} args{s}" vm sem t
                t := t'
                out := out ++ ls'.toArray
        | _ =>
          match exprOf p b with
          | .none => pure ()
          | .some e =>
            let vm := VmRows.run executableRows code (vmEnv p pi cfg [] [] fnRows)
            let sem := (eval Contract.fuel env false [] e).map fun v => (v, ({} : Vm.Effects))
            let (t', ls') := judge s!"{what} cfg{k}" vm sem t
            t := t'
            out := out ++ ls'.toArray
  out := out.push s!"sum {t.agree} {t.bothFail} {t.diverge} {t.same} {t.differ} {t.refused} {t.undecoded}"
  return out.toList

/-- The plan crate's opcode table against `Vm.opcodes`. -/
def checkOpcodes (rust : List (String × List Operand)) : List String :=
  if rust == Vm.opcodes then [] else
  ["OPCODES the plan's table differs from Vm.opcodes"] ++
  ((rust.zip Vm.opcodes).zipIdx.filterMap fun (((a, x), (b, y)), i) =>
    if a == b && x == y then Option.none else Option.some s!"OPCODES {i}: plan {a} {repr x}, lean {b} {repr y}") ++
  (if rust.length != Vm.opcodes.length then [s!"OPCODES plan has {rust.length}, lean {Vm.opcodes.length}"] else [])

end Contract.LowerCheck
