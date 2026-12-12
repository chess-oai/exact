/-
View rendering and instance-owned requests (LLP 1035.005.004), over
expression evaluation and settlement (`Contract.Settle`).
-/
import Contract.Settle

namespace Contract

/-! ## A child's requests (LLP 1035.005.004) -/

/-- The name an instance keeps a request's arguments under, beside its
value: absent while the request is idle (D2). No authored name has an `@`. -/
def ownedArgs (x : String) : String := x ++ "@args"

/-- Set `x` in an instance's slots, adding it when absent. -/
def putSlot (s : List (String × Value)) (x : String) (v : Value) : List (String × Value) :=
  if (lookup x s).isSome then s.map (fun (y, w) => if x == y then (y, v) else (y, w)) else s ++ [(x, v)]

/-- Whether `x` is a child's resource, one each instance owns. -/
def isOwned (p : Program) (x : String) : Bool :=
  p.resources.any fun r => r.name == x && r.owner.isSome

/-- An environment in an instance's rows: each request its rows' instances
own reads as a resource, holding its value where its type admits it,
current unless idle. -/
def Env.withOwned (env : Env) : Env :=
  let own := env.rows.filter fun (x, v) =>
    env.prog.resources.any fun r => r.name == x && r.owner.isSome && conforms env.prog v r.ty
  { env with
    resources := own ++ env.resources,
    idle := (own.filter fun (x, _) => (lookup (ownedArgs x) env.rows).isNone).map (·.1) ++
      env.idle.filter fun x => !isOwned env.prog x }

@[simp] theorem Env.withOwned_prog (env : Env) : env.withOwned.prog = env.prog := rfl
@[simp] theorem Env.withOwned_slots (env : Env) : env.withOwned.slots = env.slots := rfl
@[simp] theorem Env.withOwned_derives (env : Env) : env.withOwned.derives = env.derives := rfl
@[simp] theorem Env.withOwned_rows (env : Env) : env.withOwned.rows = env.rows := rfl
@[simp] theorem Env.withOwned_now (env : Env) : env.withOwned.now = env.now := rfl

/-- The requests an arm instance owns, settled in its scope (D2): each
child resource whose owner is the arm, in declaration order, its `when`
and arguments read with the instance's slots and locals. A request keeps
its value while its arguments are those the value answers; one asked anew
asks the oracle, whose every answer is synchronous; a closed `when` keeps
the value (its placeholder before any), idle, with no arguments, so the
render that opens it asks again. Passes repeat while a request changes, so
one whose arguments read another's answer asks on that answer.

Its slots are kept only where each holds a value its slot type admits (a
request's name is no state's, so any), as `armSlots` checks a fresh slot.
An evaluation that fails, as a gate or argument reading a pending root
resource, refuses the render: the semantics models every owned answer as
synchronous (D2), and nothing here waits. -/
def settleOwned (fuel : Nat) (o : Oracle) (env : Env) (ls : Locals) (owner : Nat × Nat)
    (slots : List (String × Value)) : Result (List (String × Value)) :=
  let rs := env.prog.resources.filter (·.owner == Option.some owner)
  let rec go : Nat → List (String × Value) → Result (List (String × Value))
    | 0, _ => .error (.refused "an instance's requests did not settle")
    | n + 1, slots => do
      let mut s := slots
      let mut changed := false
      for r in rs do
        let env' := ({ env with rows := s ++ env.rows } : Env).withOwned
        let isOpen ← match r.gate with
          | .none => pure true
          | .some g => do pure ((← eval fuel env' false ls g) matches .bool true)
        if !isOpen then
          let v := (lookup r.name s).getD (placeholderValue env.prog r env.resources)
          if !conforms env.prog v r.ty then throw (.refused s!"resource `{r.name}` of the wrong shape")
          if (lookup r.name s).isNone || (lookup (ownedArgs r.name) s).isSome then changed := true
          s := (putSlot s r.name v).filter (·.1 != ownedArgs r.name)
        else
          let args ← evalList fuel env' false ls r.args
          let kept := match lookup r.name s, lookup (ownedArgs r.name) s with
            | .some _, .some (.list old) => argsEq old args
            | _, _ => false
          if !kept then
            let v ← o.ask r.source args r.name
            if !conforms env.prog v r.ty then throw (.refused s!"resource `{r.name}` of the wrong shape")
            s := putSlot (putSlot s r.name v) (ownedArgs r.name) (.list args)
            changed := true
      if !changed then return s
      go n s
  match go (rs.length + 2) slots with
  | .ok s =>
    if s.all fun (x, v) => conforms env.prog v (slotTy env.prog x) then .ok s
    else .error (.refused "an instance's request in a slot of another type")
  | .error (.unsupported m) => .error (.unsupported m)
  | .error (.refused m) => .error (.refused m)
  | .error _ => .error (.refused "an instance's request did not evaluate")

/-! ## Rendering -/

/-- A row's identity: the `each` it belongs to, its key (a string, a
finite number with `-0` read as `0`, or a bool; anything else fails the
render, as the runner's `key_text` does), and how many
earlier rows of that list had the same key (the runner's `dup`). A row in
a nested `each` is named by its path from the outermost. -/
abbrev RowId := List (Nat × Value × Nat)

/-- The binder values the render chose for one live region instance. -/
structure RowFrame where
  item : Option Value := .none
  index : Option Nat := .none
  bound : Option Value := .none
  deriving Repr, Inhabited

/-- Each live row's slots. The renderer also adds empty marker rows after
an instance to retain its item, index, or match binding. Their tag is
outside the program's region tags, so they cannot name an authored row. -/
abbrev RowStore := List (RowId × List (String × Value))

def RowStore.find (rs : RowStore) (id : RowId) : Option (List (String × Value)) :=
  (rs.find? fun (i, _) => i.length == id.length &&
    (i.zip id).all fun ((t, k, d), (t', k', d')) => t == t' && d == d' && Value.same k k').map (·.2)

def regionTags : List Node → List Nat
  | [] => []
  | .element _ _ _ _ children :: rest => regionTags children ++ regionTags rest
  | .when tag _ thn els :: rest => tag :: (regionTags thn ++ regionTags els ++ regionTags rest)
  | .matchN tag _ _ someNodes noneNodes :: rest =>
    tag :: (regionTags someNodes ++ regionTags noneNodes ++ regionTags rest)
  | .each tag _ _ _ _ body :: rest => tag :: (regionTags body ++ regionTags rest)

/-- A tag no authored region has. It distinguishes render-owned frame
markers from live instance rows without changing the row-store type. -/
def instanceMarkerTag (p : Program) : Nat :=
  (regionTags p.view).foldl max 0 + 1

def frameMarkerIds (p : Program) (id : RowId) (frame : RowFrame) : List RowId :=
  let marker (kind : Nat) (value : Value) : RowId :=
    id ++ [(instanceMarkerTag p, value, kind)]
  (frame.item.map (marker 0)).toList ++
    (frame.index.map (fun i => marker 1 (.num (F64.ofNat i)))).toList ++
    (frame.bound.map (marker 2)).toList

def frameMarkers (p : Program) (id : RowId) (frame : RowFrame) : RowStore :=
  (frameMarkerIds p id frame).map fun marker => (marker, [])

def recordInstance (p : Program) (live : RowStore) (id : RowId)
    (slots : List (String × Value)) (frame : RowFrame) : RowStore :=
  live ++ [(id, slots)] ++ frameMarkers p id frame

/-- A rendered element: what the view shows and what a host can address. -/
structure VNode where
  tag : String
  testId : Option String
  /-- The first positional argument, displayed: a `text`'s text. -/
  text : Option String
  /-- (event, action, curried arguments): the arguments are evaluated when
  the event arrives, in the element's scope (`locals`, `rows`) against the
  configuration then — the same state the element was rendered from, but
  the clock may have moved since (`performanceNow()`). -/
  handlers : List (String × String × List Expr)
  /-- The names bound where the element stands. -/
  locals : Locals
  /-- The form control it is, when not a text field (`select`, or an
  `input` whose literal `type` is `checkbox`, `radio`, `range`, `date`, …): its
  payloads follow HTML's rules, which the semantics leaves out. -/
  control : Option String := .none
  /-- A synthetic group around a virtualized list's data region: the
  observation omits those rows and retains authored fixed children. -/
  windowed : Bool := false
  navigation : TabInfo := {}
  /-- The rows this element stands in, innermost first. -/
  rows : List RowId
  children : List VNode
  deriving Inhabited

structure RenderCx where
  env : Env
  store : RowStore
  rows : List RowId := []
  tabs : TabCx := {}
  /-- What the instances' requests ask (LLP 1035.005.004 D2). -/
  oracle : Oracle := {}
  enterFrame : RowFrame := {}

/-- An element's text: the first positional argument, displayed, of a tag
whose positional is its text (`text`, `tspan`, `option`). -/
def elementText (fuel : Nat) (env : Env) (ls : Locals) (tag : String) (pos : List Expr) :
    Result (Option String) :=
  match pos with
  | e :: _ =>
    if tag == "text" || tag == "tspan" || tag == "option" then do
      match ← unsetRefused (eval fuel env false ls e) with
      | .some v => pure (Option.some (← v.display))
      | .none => pure Option.none
    else pure Option.none
  | [] => pure Option.none

/-- An element's `testId`, displayed. -/
def elementTestId (fuel : Nat) (env : Env) (ls : Locals) (props : List (String × Expr)) :
    Result (Option String) :=
  match lookupField "testId" props with
  | .some e => do
    match ← unsetRefused (eval fuel env false ls e) with
    | .some v => pure (Option.some (← v.display))
    | .none => pure Option.none
  | .none => pure Option.none

/-- The form control an element is, when not a text field. -/
def elementControl (tag : String) (props : List (String × Expr)) : Option String :=
  if tag == "select" then Option.some "select"
  else if tag == "input" then
    match lookupField "type" props with
    | .some (.str t) =>
      if ["checkbox", "radio", "file", "range", "date", "time", "datetime-local"].contains t.toLower
      then Option.some t else Option.none
    | _ => Option.none
  else Option.none

/-- The navigation fact that decides whether an element's children render. -/
def elementNavigation (fuel : Nat) (env : Env) (ls : Locals) (tabs : TabCx)
    (props : List (String × Expr)) : Result TabInfo := do
  let values ← (tabProps props).mapM fun (name, e) => do
    pure (name, ← unsetRefused (eval fuel env false ls e))
  pure (tabs.element props (values.filterMap fun (n, v) => v.map (n, ·)))

def TabInfo.rendersChildren (navigation : TabInfo) : Bool := navigation.opened

/-- Render a view. Returns the elements and the rows that are live after
it (their slots, kept from `store` or initialized now). -/
def render : Nat → RenderCx → Locals → List Node → RowStore → Result (List VNode × RowStore)
  | 0, _, _, _, _ => .error outOfFuel
  | _ + 1, _, _, [], live => .ok ([], live)
  | fuel + 1, cx, ls, n :: rest, live => do
    let (here, live) ← (match n with
      | .element tag pos props hs children => do
        let text ← elementText fuel cx.env ls tag pos
        let testId ← elementTestId fuel cx.env ls props
        let navigation ← elementNavigation fuel cx.env ls cx.tabs props
        let windowed := tag == "list" && ((lookupField "virtualized" props).map tabLiteral matches .some (.bool true))
        -- Only the direct data region is hidden from observation and tab discovery.
        let children := if windowed then children.map (fun child => match child with
          | .each .. => .element "#window" [] [] [] [child]
          | _ => child) else children
        let (kids, live) ← (if navigation.rendersChildren then
          render fuel { cx with tabs := cx.tabs.children props } ls children live
          else pure ([], live))
        pure ([{ tag, testId, text, handlers := hs, locals := ls, rows := cx.rows,
                 control := elementControl tag props,
                 windowed := tag == "#window",
                 navigation, children := kids : VNode }], live)
      | .when tag c thn els => do
        match ← eval fuel cx.env false ls c with
        | .bool true => renderArm fuel { cx with enterFrame := {} } ls tag 0 thn live
        | .bool false => renderArm fuel { cx with enterFrame := {} } ls tag 1 els live
        | _ => .error (.type "`when` on a value that is not a bool")
      | .matchN tag s x sm nn => do
        match ← eval fuel cx.env false ls s with
        | .some v =>
          renderArm fuel { cx with enterFrame := { bound := some v } } ((x, v) :: ls) tag 0 sm live
        | .none => renderArm fuel { cx with enterFrame := {} } ls tag 1 nn live
        | _ => .error (.type "`match` on a value that is not an option")
      | .each tag x ix list key body => do
        let items ← (← eval fuel cx.env false ls list).asList
        renderRows fuel cx ls tag x ix key body items 0 [] live : Result (List VNode × RowStore))
    let (more, live) ← render fuel { cx with tabs := cx.tabs.next } ls rest live
    pure (here ++ more, live)
where
  /-- The slots an arm instance owns: kept from `store`, or initialized in
  the arm's scope now (an initializer may read the item or binding). -/
  armSlots : Nat → RenderCx → Locals → RowId → Nat × Nat → Result (List (String × Value))
    | fuel, cx, ls, id, owner =>
      match cx.store.find id with
      | .some s => .ok s
      | .none => do
        let mut s : List (String × Value) := []
        for st in cx.env.prog.states do
          if st.owner == Option.some owner then
            let env := { cx.env with rows := s ++ cx.env.rows }
            let v ← eval fuel env false ls st.init
            if !conforms cx.env.prog v st.ty then
              throw (unfit (typed cx.env.prog v st.ty)
                s!"slot `{st.name}` initialized with a number that is not finite"
                s!"slot `{st.name}` initialized with a value of the wrong type")
            s := s ++ [(st.name, v)]
        -- A child's mutation holds no answer until the instance sends it
        -- (its slot type, `option`, admits `none`: its name is no state's).
        for m in cx.env.prog.mutations do
          if m.owner == Option.some owner && conforms cx.env.prog Value.none (slotTy cx.env.prog m.name) then
            s := s ++ [(m.name, Value.none)]
        pure s
  /-- A `when` or `match` arm: an instance of its own, named by the arm. -/
  renderArm : Nat → RenderCx → Locals → Nat → Nat → List Node → RowStore →
      Result (List VNode × RowStore)
    | 0, _, _, _, _, _, _ => .error outOfFuel
    | fuel + 1, cx, ls, tag, arm, body, live => do
      let id : RowId := (cx.rows.head?.getD []) ++ [(tag, Value.num (F64.ofNat arm), 0)]
      let slots ← armSlots fuel cx ls id (tag, arm)
      let slots ← settleOwned fuel cx.oracle cx.env ls (tag, arm) slots
      let cx' : RenderCx := { cx with
        env := Env.withOwned { cx.env with rows := slots ++ cx.env.rows }, rows := id :: cx.rows,
        tabs := cx.tabs.enter (.num (F64.ofNat arm)), enterFrame := {} }
      render fuel cx' ls body (recordInstance cx.env.prog live id slots cx.enterFrame)
  /-- The rows of an `each`, in list order. `seen` holds the keys of the
  rows before this one, for `dup`. -/
  renderRows : Nat → RenderCx → Locals → Nat → String → Option String → Expr → List Node →
      List Value → Nat → List Value → RowStore → Result (List VNode × RowStore)
    | 0, _, _, _, _, _, _, _, _, _, _, _ => .error outOfFuel
    | _ + 1, _, _, _, _, _, _, _, [], _, _, live => .ok ([], live)
    | fuel + 1, cx, ls, tag, x, ix, key, body, item :: items, i, seen, live => do
      let ls' := (x, item) :: ls
      let ls' := match ix with
        | .some n => (n, Value.num (F64.ofNat i)) :: ls'
        | .none => ls'
      let k ← rowKey (← eval fuel cx.env false ls' key)
      let dup := (seen.filter (Value.same k ·)).length
      let id : RowId := (cx.rows.head?.getD []) ++ [(tag, k, dup)]
      -- The row's slots: kept, or initialized from their initializers in
      -- the row's own scope (an initializer may read the item).
      let slots ← armSlots fuel cx ls' id (tag, 0)
      let slots ← settleOwned fuel cx.oracle cx.env ls' (tag, 0) slots
      let cx' : RenderCx := { cx with
        env := Env.withOwned { cx.env with rows := slots ++ cx.env.rows },
        rows := id :: cx.rows, tabs := cx.tabs.enter k dup, enterFrame := {} }
      let frame : RowFrame := { item := some item, index := some i }
      let (vs, live) ← render fuel cx' ls' body
        (recordInstance cx.env.prog live id slots frame)
      let (more, live) ← renderRows fuel cx ls tag x ix key body items (i + 1) (seen ++ [k]) live
      pure (vs ++ more, live)

/-- The selection sees the instance tree, without virtualized rows. -/
def tabIndex : List VNode → Tabs.Index
  | [] => []
  | n@{ children, .. } :: rest => n.navigation ::
      ((if n.windowed then [] else tabIndex children) ++ tabIndex rest)

/-- The tab context from which render and validation traverse a configuration. -/
def renderTabContext (o : Oracle) (view : List VNode) : TabCx :=
  { opened := Tabs.visited (tabIndex view), every := o.everyTab }

/-- Render empty waiting panels, then open the ones selection requires.
Each pass retains the preceding pass's initialized slots. The bound only
limits a render that keeps discovering more nested panels. -/
def renderTabs : Nat → RenderCx → Result (List VNode × RowStore)
  | 0, _ => .error outOfFuel
  | n + 1, cx => do
    let (view, live) ← render fuel cx [] cx.env.prog.view []
    let opened := Tabs.toOpen (tabIndex view)
    if opened.isEmpty then pure (view, live) else
      renderTabs n { cx with
        store := live,
        tabs := { cx.tabs with opened := Tabs.visited (tabIndex view) ++ opened } }

end Contract
