/-
The Lean half of `difftest expansion`: the Lean expander's output on a
file's component-level embedding against the Rust expander's (the flat
embedding `contract lean` emits), structurally; and the component-level
semantics against the flat semantics, by observation.

Structure is compared declaration by declaration and node by node, through
`repr`, with Lean's lifted names read as Rust's (`structDiff`). Types are
compared apart: a child's states and parameters carry
the types the checker gave the child standalone, the flat embedding the
types it inferred in the expansion, which may be more precise. A lifted
type that differs is a difference, except a curried argument's hidden
parameter's, whose flat type need only be at least the expansion's
(`paramsAgree`).
-/
import Contract.Expand
import Contract.CompSem
import Contract.Types

namespace Contract.ExpandCheck

open Contract Components

def StateDecl.untyped (s : StateDecl) : StateDecl := { s with ty := .unknown }
def ActionDecl.untyped (a : ActionDecl) : ActionDecl :=
  { a with params := a.params.map fun (p, _) => (p, .unknown) }

/-- A `repr` on one line. -/
def oneLine (s : String) : String :=
  " ".intercalate ((s.splitOn "\n").map fun l => l.trimAscii.toString)

/-- The first index where two lists' items are not `same`, with both. -/
def firstDiffBy {α} [Repr α] (same : α → α → Bool) (what : String) (xs ys : List α) :
    Option String :=
  let rec go : Nat → List α → List α → Option String
    | _, [], [] => .none
    | i, x :: _, [] => .some s!"{what}[{i}]: lean has {oneLine (reprStr x)}, rust has nothing"
    | i, [], y :: _ => .some s!"{what}[{i}]: rust has {oneLine (reprStr y)}, lean has nothing"
    | i, x :: xs, y :: ys =>
      if same x y then go (i + 1) xs ys
      else .some s!"{what}[{i}]: lean {oneLine (reprStr x)} ≠ rust {oneLine (reprStr y)}"
  go 0 xs ys

/-- The first index where two lists' `repr`s differ, with both. -/
def firstDiff {α} [Repr α] (what : String) (xs ys : List α) : Option String :=
  firstDiffBy (fun x y => reprStr x == reprStr y) what xs ys

/-- A lifted member's name `x#ns` (or its placeholder row `x#ns#else`) as
its member, its use's namespace, and any `#else` suffix. -/
private def lifted? (name : String) : Option (String × String × String) :=
  match name.splitOn "#" with
  | [x, ns] => if x.isEmpty || ns.isEmpty then none else some (x, ns, "")
  | [x, ns, "else"] => if x.isEmpty || ns.isEmpty then none else some (x, ns, "#else")
  | _ => none

/-- Each use's number in Lean's expansion with its digest in Rust's, read
from the declarations the two hold at the same index: where Lean's is a
lifted member's, `x#n`, Rust's must be one too, `y#h`, `h` 64 lowercase hex
digits. A number paired with two digests, or a digest with two numbers, is
an error. -/
private def namespaceRenaming (l r : Program) : Except String (List (String × String)) := do
  let pairs {α} (name : α → String) (ls rs : List α) : List (String × String) :=
    (ls.zip rs).map fun (a, b) => (name a, name b)
  let names := pairs StateDecl.name l.states r.states ++ pairs ActionDecl.name l.actions r.actions ++
    pairs ResourceDecl.name l.resources r.resources ++ pairs MutationDecl.name l.mutations r.mutations ++
    pairs TaskDecl.name l.tasks r.tasks
  let mut namespaces : List (String × String) := []
  for (leanName, rustName) in names do
    let some (_, n, _) := (lifted? leanName).filter (·.2.1.toList.all Char.isDigit) | continue
    let digest (h : String) := h.length == 64 && h.toList.all fun c => c.isDigit || ('a' ≤ c && c ≤ 'f')
    let some (_, h, _) := (lifted? rustName).filter (digest ·.2.1)
      | throw s!"lifted names: lean {leanName}, rust {rustName} carries no use's digest"
    if let some (number, digest) := namespaces.find? fun (number, digest) => number == n || digest == h then
      if digest != h || number != n then
        throw s!"namespace conflict at lean {leanName}, rust {rustName}: rust #{digest} is paired with lean #{number}"
    else
      namespaces := (n, h) :: namespaces
  return namespaces

/-- `x#n` as `x#h` (and `x#n#else` as `x#h#else`) where `n` is paired with `h`;
any other name unchanged. -/
private def renameNamespace (namespaces : List (String × String)) (name : String) : String :=
  match lifted? name with
  | some (x, n, suffix) => ((namespaces.lookup n).map (x ++ "#" ++ · ++ suffix)).getD name
  | none => name

/-- `e` with `name` applied wherever a declaration is named: a string
literal is data. -/
private partial def renameExpr (name : String → String) : Expr → Expr
  | e@(.num _) | e@(.str _) | e@(.bool _) | e@.none => e
  | .list items => .list (items.map (renameExpr name))
  | .some e => .some (renameExpr name e)
  | .template parts => .template (parts.map (renameExpr name))
  | .var n => .var (name n)
  | .member e field => .member (renameExpr name e) field
  | .call head args => .call (name head) (args.map (renameExpr name))
  | .record shape base fields =>
    .record shape (base.map (renameExpr name)) (fields.map fun (field, e) => (field, renameExpr name e))
  | .unary op e => .unary op (renameExpr name e)
  | .binary op a b => .binary op (renameExpr name a) (renameExpr name b)
  | .ternary c a b => .ternary (renameExpr name c) (renameExpr name a) (renameExpr name b)
  | .matchOpt subject x a b => .matchOpt (renameExpr name subject) x (renameExpr name a) (renameExpr name b)
  | .arrow params body => .arrow params (renameExpr name body)
  | .letE x value body => .letE x (renameExpr name value) (renameExpr name body)
  | .named n e => .named n (renameExpr name e)
  | .typed e ty => .typed (renameExpr name e) ty

private partial def renameStmt (name : String → String) : Stmt → Stmt
  | .letS x e => .letS x (renameExpr name e)
  | .assign target e => .assign (name target) (renameExpr name e)
  | .command command args => .command command (args.map (renameExpr name))
  | .send target source args => .send (name target) source (args.map (renameExpr name))
  | .refresh target => .refresh (name target)
  | .ifS c a b => .ifS (renameExpr name c) (a.map (renameStmt name)) (b.map (renameStmt name))
  | .matchS subject x a b =>
    .matchS (renameExpr name subject) x (a.map (renameStmt name)) (b.map (renameStmt name))
  | .call action args => .call (name action) (args.map (renameExpr name))

private partial def renameNode (name : String → String) : Node → Node
  | .element tag pos props handlers children =>
    .element tag (pos.map (renameExpr name)) (props.map fun (prop, e) => (prop, renameExpr name e))
      (handlers.map fun (event, action, args) => (event, name action, args.map (renameExpr name)))
      (children.map (renameNode name))
  | .when tag c a b => .when tag (renameExpr name c) (a.map (renameNode name)) (b.map (renameNode name))
  | .each tag x index list key body =>
    .each tag x index (renameExpr name list) (renameExpr name key) (body.map (renameNode name))
  | .matchN tag subject x a b =>
    .matchN tag (renameExpr name subject) x (a.map (renameNode name)) (b.map (renameNode name))

/-- The first structural difference between the Lean expansion `l` and the
Rust one `r`, types aside. Rust names a use's lifted members `x#h`, `h`
the SHA-256 of the use's place in hexadecimal (inline/use_node.rs), which
keeps a slot with its owner across a plan replacement; the semantics models
no replacement, and `Expand.lifted` writes the expansion counter, `x#n`. So
each of Lean's names and references `x#n` is read as `x#h` (`namespaceRenaming`)
before the `repr`s are compared, and Rust's side is compared as written: a
lifted name agrees only where both expansions name the same member of
paired uses. The report shows each expander's own spelling. -/
def structDiff (l r : Program) : Option String :=
  match namespaceRenaming l r with
  | .error e => some e
  | .ok namespaces =>
    let name := renameNamespace namespaces
    let expr := renameExpr name
    let diff {α} [Repr α] (rename : α → α) :=
      firstDiffBy (fun x y => reprStr (rename x) == reprStr y)
    diff (fun (s : StateDecl) => { s with name := name s.name, init := expr s.init })
      "states" (l.states.map StateDecl.untyped) (r.states.map StateDecl.untyped) <|>
    firstDiff "derives" l.derives r.derives <|>
    diff (fun (r : ResourceDecl) => { r with
      name := name r.name
      args := r.args.map expr
      gate := r.gate.map expr
      each := r.each.map fun e => { e with list := expr e.list, key := e.key.map expr } })
      "resources" l.resources r.resources <|>
    diff (fun (m : MutationDecl) => { m with
      name := name m.name
      refreshes := m.refreshes.map name
      andThen := m.andThen.map name
      thenArgs := m.thenArgs.map expr }) "mutations" l.mutations r.mutations <|>
    diff (fun (a : ActionDecl) => { a with name := name a.name, body := a.body.map (renameStmt name) })
      "actions" (l.actions.map ActionDecl.untyped) (r.actions.map ActionDecl.untyped) <|>
    diff (fun (t : TaskDecl) => { t with
      name := name t.name
      action := name t.action
      ms := expr t.ms
      args := t.args.map expr
      gate := t.gate.map expr
      key := t.key.map expr }) "tasks" l.tasks r.tasks <|>
    diff (renameNode name) "view" l.view r.view <|>
    firstDiff "fns" l.fns r.fns <|>
    firstDiff "routes" l.routes r.routes <|>
    (if reprStr l.router == reprStr r.router then .none else .some "router") <|>
    firstDiff "moduleEffects" l.moduleEffects r.moduleEffects

private def digestA := "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
private def digestB := "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"

private def liftedView (state resource color : String) : List Node :=
  [.element "text" [.var ("count#" ++ state), .var ("data#" ++ resource)]
    [("color", .str color)] [] []]

private def liftedNames (a b : String) : Program :=
  { states := [{ name := "count#" ++ a, ty := .number, init := .num 0 }],
    resources := [{ name := "data#" ++ b, ty := .number, source := "fetch", args := [] }],
    view := liftedView a b "#ff0000" }

#guard (structDiff (liftedNames "1" "12") (liftedNames digestA digestB)).isNone

#guard ((structDiff (liftedNames "1" "12") (liftedNames digestA digestA)).getD "").startsWith
  ("namespace conflict at lean data#12, rust data#" ++ digestA)
#guard ((structDiff (liftedNames "1" "1") (liftedNames digestA digestB)).getD "").startsWith
  ("namespace conflict at lean data#1, rust data#" ++ digestB)

#guard
  let r := liftedNames digestA digestB
  let view := liftedView digestB digestB "#ff0000"
  ((structDiff (liftedNames "1" "12") { r with view }).getD "").startsWith "view[0]"

#guard
  let r := liftedNames digestA digestB
  let states := r.states.map fun s => { s with name := "total#" ++ digestA }
  ((structDiff (liftedNames "1" "12") { r with states }).getD "").startsWith "states[0]"

#guard
  let r := liftedNames digestA digestB
  let view := liftedView digestA digestB "#00ff00"
  ((structDiff (liftedNames "1" "12") { r with view }).getD "").startsWith "view[0]"

#guard
  let r := liftedNames digestA digestB
  let view := liftedView "1" digestB "#ff0000"
  ((structDiff (liftedNames "1" "12") { r with view }).getD "").startsWith "view[0]"

#guard ((structDiff (liftedNames "1" "12") (liftedNames "1" "12")).getD "").startsWith
  "lifted names: lean count#1, rust count#1 "

private def receipt (suffix literal : String) : Program :=
  { states := [{ name := "count#" ++ suffix, ty := .number, init := .num 0 }],
    view := [.element "text" [.str literal] [] [] []] }

#guard ((structDiff (receipt "1" "receipt#1")
  (receipt digestA ("receipt#" ++ digestA))).getD "").startsWith "view[0]"

#guard
  let literal := "receipt#" ++ digestA
  (structDiff (receipt "1" literal) (receipt digestA literal)).isNone

#guard
  let l := liftedNames "1" "12"
  let r := liftedNames digestA digestB
  let l := { l with view := liftedView "12" "12" "#ff0000" }
  let r := { r with view := liftedView (digestA ++ "2") digestB "#ff0000" }
  ((structDiff l r).getD "").startsWith "view[0]"

-- Every place a lifted name stands, beside a view binder and a hidden
-- parameter of the same use, which keep their spelling.
private def liftedMembers (ns : String) : Program :=
  let x := fun (member : String) => member ++ "#" ++ ns
  { states := [{ name := x "count", ty := .number, init := .var (x "count") }],
    resources := [{ name := x "data", ty := .number, source := "fetch", args := [.var (x "count")],
                    gate := some (.var (x "count")) }],
    mutations := [{ name := x "save", ty := .bool, refreshes := [x "data"], andThen := some (x "bump"),
                    thenArgs := [.var (x "count")] }],
    actions := [
      { name := x "bump", params := [("@capture:1:0", .unknown)],
        body := [.assign (x "count") (.call (x "data") []), .send (x "save") "write" [.var (x "count")],
                 .refresh (x "data")] },
      { name := "run", params := [], body := [.call (x "bump") [.var "row#view1"]] }],
    tasks := [{ name := x "tick", kind := .every, ms := .var (x "count"), action := x "bump",
                args := [.var (x "count")] }],
    view := [.element "button" [.var "row#view1"] [] [("press", x "bump", [.var (x "count")])] []] }

#guard (structDiff (liftedMembers "1") (liftedMembers digestA)).isNone

-- A child's source-backed placeholder row `x#n#else` pairs with Rust's
-- `x#h#else`; a swapped suffix or mismatched namespace is still a difference.
private def answerResources (answer placeholder : String) : Program :=
  { resources := [
      { name := answer, ty := .string, source := "fetchValue", args := [] },
      { name := placeholder, ty := .string, source := "fallback", args := [] }] }

#guard
  let l := answerResources "answer#1" "answer#1#else"
  let r := answerResources ("answer#" ++ digestA) ("answer#" ++ digestA ++ "#else")
  (structDiff l r).isNone

#guard
  let l := answerResources "answer#1" "answer#else#1"
  let r := answerResources ("answer#" ++ digestA) ("answer#" ++ digestA ++ "#else")
  ((structDiff l r).getD "").startsWith "resources[1]"

#guard
  let l := answerResources "answer#1" "answer#2#else"
  let r := answerResources ("answer#" ++ digestA) ("answer#" ++ digestA ++ "#else")
  ((structDiff l r).getD "").startsWith
    ("namespace conflict at lean answer#2#else, rust answer#" ++ digestA)

/-- A curried argument's hidden parameter, `@capture:n:aI:J` (a prop's or an
inject's is `@capture:n:i`). -/
def curried (x : String) : Bool :=
  match x.splitOn ":" with
  | ["@capture", _, a, _] => a.startsWith "a"
  | _ => false

/-- One action's flat parameter types against the Lean expansion's: the
same, except a curried argument's hidden parameter's, which need only be at
least the expansion's (`Ty.le`). Both expansions leave it `?`, as inline.rs gives
it no type; the checker types it from the handler that binds its action
(`press=go#1(3)`: `number`), as it does any untyped parameter. -/
def paramsAgree (l r : List (String × Ty)) : Bool :=
  Ty.leAll (l.map (·.2)) (r.map (·.2)) &&
    (l.zip r).all fun ((x, a), (_, b)) => curried x || a == b

/-- The first lifted declaration whose flat type differs from its type in
the Lean expansion, as `paramsAgree` allows. -/
def typeDiff (l r : Program) : Option String :=
  firstDiff "state types" (l.states.map (·.ty)) (r.states.map (·.ty)) <|>
  firstDiffBy paramsAgree "parameter types" (l.actions.map (·.params)) (r.actions.map (·.params))

-- A curried argument the checker typed is no difference
-- (corpus/actions/calls/prop-row); on it, a conflict or a type the flat
-- embedding lost is. Any other parameter's types must be the same, `?`
-- against `number` included.
#guard paramsAgree [("n", .number), ("@capture:0:a1:0", .unknown)]
  [("n", .number), ("@capture:0:a1:0", .number)]
#guard paramsAgree [("@capture:0:a1:0", .unknown)] [("@capture:0:a1:0", .number)]
#guard !paramsAgree [("@capture:0:a1:0", .number)] [("@capture:0:a1:0", .string)]
#guard !paramsAgree [("@capture:0:a1:0", .number)] [("@capture:0:a1:0", .unknown)]
#guard !paramsAgree [("n", .unknown)] [("n", .number)]
#guard !paramsAgree [("@capture:0:1", .unknown)] [("@capture:0:1", .number)]
#guard !paramsAgree [("@capture:0:a1:0", .unknown)] []

-- A virtualized panel must keep its `each` directly under the list: the
-- collection owns its rows. A synthetic panel arm would hide that `each`.
private def listPanel : CProgram :=
  { root := { name := "App", view := [
      .element "main" [] [("navigationKey", .str "a"), ("navigationBack", .str "back")] [] [
        .element "list" [] [("role", .str "tabpanel"), ("virtualized", .bool true)] [] [
          .each 0 "item" .none (.list []) (.var "item") [
            .element "text" [.var "item"] [] [] []]]] ] } }

#guard match Expand.expand listPanel with
  | .ok { view := [.element _ _ _ _ [.element "list" _ _ _ [.each ..]]], .. } => true
  | _ => false

-- The corpus's fixed device facts cannot reveal a refresh sent to the
-- wrong resource. Check the component action's effects before settlement.
private def childFacts : CProgram :=
  { root := { name := "App" }, components := [{ name := "Child", resources := [
      { name := "viewport", ty := .record "Viewport", source := "exactViewport", args := [] },
      { name := "page", ty := .record "Page", source := "exactPage", args := [] }] }] }

private def childFactsEnv : CompSem.CEnv :=
  { prog := childFacts, root := { prog := CompSem.rootProgram childFacts, slots := [] }, store := [] }

#guard match CompSem.cexec 10 childFactsEnv (.inst "Child" [] []) []
    [.refresh "viewport", .refresh "page"] {} with
  | .ok fx => fx.flat.refreshes == ["viewport@Child", "page@Child"]
  | _ => false

-- Before settlement, a child's status read must reach its resource,
-- rather than report the quiet status of an unknown name.
#guard ["pending", "failed", "failure", "current"].all fun which =>
  ["viewport", "page"].all fun name =>
    match CompSem.ceval 10 childFactsEnv (.inst "Child" [] []) [] (.call which [.var name]) with
    | .error .pending => true
    | _ => false

private def typingProgram (events : List String) : CProgram :=
  { root := {
      name := "App",
      states := [{ name := "text", ty := .string, init := .str "" }],
      actions := [
        { name := "input", params := [("value", .string)],
          body := [.assign "text" (.var "value")] },
        { name := "change", params := [("value", .string)],
          body := [.assign "text" (.str "changed")] }],
      view := [.element "column" [] [] [] [
        .element "input" [] [("testId", .str "field")]
          (events.map fun e => (e, e, [])) []]] } }

#guard [(["input"], "typed"), (["change"], "changed"), (["change", "input"], "typed")].all
  fun (handlers, expected) =>
    let p := typingProgram handlers
    let (c, _) := CompSem.cboot p {}
    match CompSem.cstep p {} c (.change "field" "typed") with
    | (c, .ok) => (lookup "text" c.slots).any (Value.same (.str expected))
    | _ => false

#guard
  let p := typingProgram ["input", "change"]
  let (c, _) := CompSem.cboot p {}
  match CompSem.cstep p {} c (.other "field" "change" (.some (.str "typed"))) with
  | (c, .ok) => (lookup "text" c.slots).any (Value.same (.str "changed"))
  | _ => false

private def rootContinuation : CProgram :=
  { root := {
      name := "App",
      states := [{ name := "landed", ty := .bool, init := .bool false }],
      mutations := [{ name := "ack", ty := .bool, andThen := some "finish" }],
      actions := [
        { name := "send", params := [], body := [.send "ack" "ping" []] },
        { name := "finish", params := [], body := [.assign "landed" (.bool true)] }],
      view := [.element "button" [.str "Send"] [("testId", .str "send")] [("press", "send", [])] []] } }

#guard
  let o : Oracle := { answers := [("ping", [], .bool true)] }
  let lines := CompSem.crun rootContinuation o [.tap "send", .land]
  (lines.filter fun line => line.startsWith "== " || line.startsWith "slot landed ") ==
    ["== boot", "slot landed false", "== tap \"send\"", "slot landed false", "== land", "slot landed true"]

-- A `then` and a change task both due now: one landing runs the `then` and
-- leaves the change task to the next.
#guard
  let root := rootContinuation.root
  let p : CProgram := { root := { root with
    states := root.states ++ [{ name := "followed", ty := .bool, init := .bool false }],
    actions := root.actions ++ [{ name := "follow", params := [], body := [.assign "followed" (.bool true)] }],
    tasks := [{ name := "follow", kind := .change, ms := .num 0, action := "follow" }] } }
  let o : Oracle := { answers := [("ping", [], .bool true)] }
  let read (c : CompSem.CConfig) name := (lookup name c.slots).any (Value.same (.bool true))
  let (c, _) := CompSem.cboot p o
  match CompSem.crunAction p o c .root "send" [] with
  | (c, .ok) =>
    match CompSem.cland p o c with
    | (c, .ok) =>
      read c "landed" && !read c "followed" &&
      match CompSem.cland p o c with
      | (c, .ok) => read c "followed"
      | _ => false
    | _ => false
  | _ => false

-- A clock step past a change task and a later timer stops after the change,
-- at its time, as `advance` and the runner do; the next step fires the
-- timer. The compiler gives every change task a key, which `cboot` refuses,
-- so no corpus case reaches this.
private def changeThenTimer : CProgram :=
  { root := {
      name := "App",
      states := [{ name := "followed", ty := .bool, init := .bool false },
                 { name := "fired", ty := .bool, init := .bool false }],
      actions := [
        { name := "follow", params := [], body := [.assign "followed" (.bool true)] },
        { name := "ding", params := [], body := [.assign "fired" (.bool true)] }],
      tasks := [
        { name := "follow", kind := .change, ms := .num 0, action := "follow" },
        -- 50: 0x4049000000000000.
        { name := "once", kind := .after, ms := .num 0x4049000000000000, action := "ding" }] } }

#guard
  let p := changeThenTimer
  let (c, _) := CompSem.cboot p {}
  let read (c : CompSem.CConfig) name := (lookup name c.slots).any (Value.same (.bool true))
  match CompSem.cadvance p {} c 100 with
  | (c, .ok) =>
    read c "followed" && !read c "fired" && c.now == 0 &&
    match CompSem.cadvance p {} c 100 with
    | (c, .ok) => read c "fired" && c.now == 100
    | _ => false
  | _ => false

#guard
  let p := changeThenTimer
  let (c, _) := CompSem.cboot p {}
  match CompSem.cland p {} c with
  | (c, .ok) =>
    (lookup "followed" c.slots).any (Value.same (.bool true)) &&
    (lookup "fired" c.slots).any (Value.same (.bool false)) && c.now == 0
  | _ => false

#guard
  let root := changeThenTimer.root
  let tasks := root.tasks.filterMap fun t =>
    if t.kind == .after then some { t with ms := .num 0 } else none
  let p := { changeThenTimer with root := { root with tasks } }
  match CompSem.cboot p {} with
  | (c, .ok) =>
    match CompSem.cland p {} c, CompSem.cadvance p {} c c.now with
    | (landed, .ok), (advanced, .ok) =>
      (lookup "fired" landed.slots).any (Value.same (.bool false)) &&
      (lookup "fired" advanced.slots).any (Value.same (.bool true))
    | _, _ => false
  | _ => false

-- Two timers due at once, the `wait=idle` one declared first: the other
-- fires first (`Timer.precedes`), as in `advance`, so the idle one's write
-- is the last. 50: 0x4049000000000000; 1 and 2: 0x3FF…, 0x4000….
private def idleTie : CProgram :=
  { root := {
      name := "App",
      states := [{ name := "last", ty := .number, init := .num 0 }],
      actions := [
        { name := "idle", params := [], body := [.assign "last" (.num 0x3FF0000000000000)] },
        { name := "busy", params := [], body := [.assign "last" (.num 0x4000000000000000)] }],
      tasks := [
        { name := "idle", kind := .after, waitKind := 4, ms := .num 0x4049000000000000, action := "idle" },
        { name := "busy", kind := .after, ms := .num 0x4049000000000000, action := "busy" }] } }

#guard
  let p := idleTie
  let (c, _) := CompSem.cboot p {}
  match CompSem.cadvance p {} c 100 with
  | (c, .ok) => (lookup "last" c.slots).any (Value.same (.num 1))
  | _ => false

-- Slot exposures (LLP 1006 §2): nested same-component `slot` lines share a span
-- and shadow; an enclosing `provide` or another component's `slot` collides.
private def slotExposeShadow : CProgram :=
  let sp : Span := { sourceId := 0, line := 12, col := 5, endCol := 16 }
  { root := {
      name := "App",
      view := [.use 0 "Group" [("v", .str "outer")] [
        .use 1 "Read" [("id", .str "before")] [],
        .use 2 "Group" [("v", .str "inner")] [
          .use 3 "Read" [("id", .str "inside")] []],
        .use 4 "Read" [("id", .str "after")] []]] },
    components := [
      { name := "Group",
        props := [{ name := "v", ty := .string }],
        derives := [{ name := "wrapped", ty := .string, body := .template [.str "[", .var "v", .str "]"] }],
        slot := true,
        exposes := [{ name := "shared", expr := .var "wrapped", span := .some sp }],
        view := [.element "column" [] [] [] [.children 0]] },
      { name := "Read",
        props := [{ name := "id", ty := .string }],
        injects := [{ name := "shared", ty := .string }],
        view := [.element "text" [.var "shared"] [("testId", .var "id")] [] []] }] }

private def hasSubstr (haystack needle : String) : Bool :=
  (haystack.splitOn needle).length > 1

#guard
  match Expand.expand slotExposeShadow with
  | .ok flat =>
    let flatOut := Observe.runScript flat {} []
    let compOut := CompSem.crun slotExposeShadow {} []
    flatOut == compOut &&
      flatOut.any (hasSubstr · "[outer]") &&
      flatOut.any (hasSubstr · "[inner]")
  | .error _ => false

#guard
  let withProvide : CProgram := {
    slotExposeShadow with
    root := { slotExposeShadow.root with
      provides := [{ name := "shared", expr := .str "app",
                     span := .some { sourceId := 0, line := 3, col := 5, endCol := 18 } }] } }
  match Expand.expand withProvide with
  | .error msg => hasSubstr msg "`Group`'s `slot` lists `shared`"
  | .ok _ => false

#guard
  let otherSlot : CProgram := {
    root := {
      name := "App",
      view := [.use 0 "Outer" [] [.use 1 "Inner" [] []]] },
    components := [
      { name := "Outer",
        slot := true,
        exposes := [{ name := "shared", expr := .str "outer",
                      span := .some { sourceId := 0, line := 7, col := 5, endCol := 20 } }],
        view := [.children 0] },
      { name := "Inner",
        slot := true,
        exposes := [{ name := "shared", expr := .str "inner",
                      span := .some { sourceId := 0, line := 12, col := 5, endCol := 20 } }],
        view := [.children 0] }] }
  match Expand.expand otherSlot with
  | .error msg => hasSubstr msg "`Inner`'s `slot` lists `shared`"
  | .ok _ => false

/-- Both checks for one case, as lines: `#expand-error`, `#struct`, `#types`
(each with what differs, or `ok`), then the flat observation after
`#flat` and the component-level one after `#comp`. -/
def report (comp : CProgram) (flat : Program) (o : Oracle) (events : List Observe.ScriptEvent) :
    List String :=
  let structural := match Expand.expand comp with
    | .error e => ["#expand-error " ++ e]
    | .ok l =>
      ["#struct " ++ (structDiff l flat).getD "ok", "#types " ++ (typeDiff l flat).getD "ok"]
  -- The component-level semantics does not model a child's mutations
  -- (`CompSem.cboot`): such a file's expansion is compared, not its meaning.
  if comp.components.any (!·.mutations.isEmpty) then
    structural ++ ["#flat", "# a child's mutations: meaning not compared", "#comp"]
  else
    structural ++ ["#flat"] ++ Observe.runScript flat o events ++ ["#comp"] ++ CompSem.crun comp o events

end Contract.ExpandCheck
