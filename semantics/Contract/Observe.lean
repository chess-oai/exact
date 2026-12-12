/-
What a differential run compares: a canonical text of a configuration.

The Rust side (`semantics/difftest/src/observe.rs`) prints the runner's
state in exactly this form; the two texts are compared line by line.

  `== <step>`              the step that produced what follows
  `outcome ok|refused|poisoned`
  `ran <handler|task|then|queue> <action> <ok|refused|poisoned>`
                           each commit attempted, in order; a queue names
                           its mutation. Boot has none.
  `# <reason>`             after a refused or poisoned outcome or `ran`;
                           commentary, never compared
  `slot <name> <value>`    each root slot, declaration order, mutations last
  `store <name> <value>`   each persisted state (LLP 1116 D5, LLP 1018 D2),
                           declaration order: `-` while absent at launch and
                           still at rest, else what the device's store keeps
  `derive <name> <value>`  each derive, declaration order
  `resource <name> <value>`
  `queued <name> <count>`   each `queue` mutation's waiting sends
  `command <name> <value>…` each command the step's commit issued
  `effect <name> <value>…`  each declared module effect the step's standing commits ran
  `view <testId> <text>`   each element with a `testId`, in preorder, but
                           omitting virtualized data rows: the runner
                           shows only its window, the semantics every row.
                           Fixed lead and trail children are observed.
                           An unopened
                           tab panel has no descendants to observe

Values: a number is `n` and its 16 hex digits of IEEE bits (every NaN is
`7ff8000000000000`); a string is quoted with `\"`, `\\`, `\n`, `\r`, `\t`
and `\u00xx` for the other controls; `true`, `false`, `()`, `none`,
`some(v)`, `[v,…]` for a list and `{v,…}` for a record.
-/
import Contract.Runtime

namespace Contract.Observe

def hex16 (n : UInt64) : String :=
  let digits := "0123456789abcdef".toList
  String.ofList ((List.range 16).reverse.map fun i =>
    digits.getD ((n >>> (UInt64.ofNat (4 * i))) &&& 0xf).toNat '0')

def quote (s : String) : String :=
  let body := s.foldl (fun acc c =>
    match c with
    | '"' => acc ++ "\\\""
    | '\\' => acc ++ "\\\\"
    | '\n' => acc ++ "\\n"
    | '\r' => acc ++ "\\r"
    | '\t' => acc ++ "\\t"
    | c => if c.toNat < 0x20 then
        acc ++ "\\u00" ++ String.ofList [ "0123456789abcdef".toList.getD (c.toNat / 16) '0',
                                         "0123456789abcdef".toList.getD (c.toNat % 16) '0']
      else acc.push c) ""
  "\"" ++ body ++ "\""

partial def value : Value → String
  | .num f => "n" ++ hex16 (Number.canonicalBits f)
  | .bool b => if b then "true" else "false"
  | .str s => quote s
  | .unit => "()"
  | .none => "none"
  | .some v => "some(" ++ value v ++ ")"
  | .list xs => "[" ++ ",".intercalate (xs.map value) ++ "]"
  | .record _ xs => "{" ++ ",".intercalate (xs.map value) ++ "}"

partial def viewLines : List VNode → List String
  | [] => []
  | n :: rest =>
    let here := match n.testId with
      | .some id => ["view " ++ quote id ++ " " ++ (n.text.map quote).getD "-"]
      | .none => []
    here ++ (if n.windowed then [] else viewLines n.children) ++ viewLines rest

def why : Err → String
  | .type w => "type: " ++ w
  | .pending => "pending"
  | .unbound x => "unbound: " ++ x
  | .unsupported w => "unsupported: " ++ w
  | .refused w => "refused: " ++ w

/-- The outcome line; a refusal's reason follows on a `#` line, which a
comparison skips (the runner names its reasons differently). -/
def outcome : Outcome → String
  | .ok => "outcome ok"
  | .refused e => "outcome refused\n# " ++ why e
  | .poisoned e => "outcome poisoned\n# " ++ why e

/-- One attempted commit within an observed step (LLP 1148 D3). -/
structure Ran where
  kind : String
  action : String
  out : Outcome

private def runHandler (p : Program) (o : Oracle) (c : Config) (n : VNode) (a : String)
    (args : List Expr) (payload : List Value) : (Config × Outcome) × List Ran :=
  let env : Env := ({ prog := p, slots := c.slots, derives := c.settled.derives,
                      resources := c.settled.resources, rows := rowSlots c.store n.rows,
                      now := c.now, idle := c.settled.idle } : Env).withOwned
  match evalList fuel env false n.locals args with
  | .error e => ((c, .refused e), [⟨"handler", a, .refused (.refused ("arguments refused: " ++ why e))⟩])
  | .ok vs =>
    let result := runAction p o c a (vs ++ payload) n.rows
    (result, [⟨"handler", a, result.2⟩])

/-- `dispatch` with the action attempted, including a refusal of its arguments. -/
def dispatchTrace (p : Program) (o : Oracle) (c : Config) (target : String) (event : String)
    (payload : Option Value) : (Config × Outcome) × List Ran :=
  if c.poisoned then ((c, .refused (.refused "poisoned")), []) else
  match findTestId target c.view with
  | .none => ((c, .refused (.refused s!"no element `{target}`")), [])
  | .some n =>
    match n.handlers.find? (·.1 == event) with
    | .none => ((c, .refused (.refused s!"`{target}` has no {event} handler")), [])
    | .some (_, a, args) =>
      if payload.isSome && n.control.isSome then
        ((c, .refused (.unsupported s!"a payload for a `{n.control.getD ""}` control")), []) else
      runHandler p o c n a args payload.toList

/-- `advance` with each attempted commit, in scheduling order. -/
def advanceTrace (p : Program) (o : Oracle) (c : Config) (t : F64)
    (applyChanges : Bool := false) : (Config × Outcome) × List Ran :=
  let due (c : Config) : Option (Timer × Nat) :=
    (c.timers.zipIdx).foldl (fun best (tm, i) =>
      if tm.next ≤ t then
        match best with
        | .none => Option.some (tm, i)
        | .some (b, j) => if tm.precedes b then Option.some (tm, i) else Option.some (b, j)
      else best) Option.none
  let pick (c : Config) : Option Clock := clockPick p c t ((due c).map (·.1.next))
  let finish (c : Config) : (Config × Outcome) × List Ran :=
    (({ c with now := if t > c.now then t else c.now }, .ok), [])
  let refused (c : Config) (e : Err) (kind action : String)
      (resume : Config → (Config × Outcome) × List Ran) :=
    let ((c, out), ran) := if applyChanges then resume c else ((c, .ok), [])
    ((c, out.afterRefusal e), ⟨kind, action, .refused e⟩ :: ran)
  -- At most `timerFireLimit` fires per advance (the runner's
  -- `TIMER_FIRE_LIMIT`), `then`s and queued sends counted; one more due is
  -- a refusal.
  let rec go : Nat → Config → (Config × Outcome) × List Ran
    | 0, c =>
      match pick c, due c with
      | .none, .none => finish c
      | _, _ => ((c, .refused (.refused "too many timer fires")), [])
    | n + 1, c =>
      if c.poisoned then ((c, .refused (.refused "poisoned")), []) else
      match pick c with
      | .some (.next m w) =>
        let c := { c with nexts := c.nexts.filter (·.1 != m), now := if c.now < w then w else c.now }
        match nextCommit p o c m with
        | (c, .ok) =>
          let (result, ran) := go n c
          (result, ⟨"queue", m, .ok⟩ :: ran)
        | (c, .refused e) => refused c e "queue" m (go n)
        | (c, out@(.poisoned _)) => ((c, out), [⟨"queue", m, out⟩])
      | .some (.andThen m w a) =>
        let reply := armedReply c.armed m
        let c := { c with armed := c.armed.filter (·.1 != m), now := if c.now < w then w else c.now }
        match thenCommit p o c a (thenArgsOf p m) [] [] reply with
        | (c, .ok) =>
          let (result, ran) := go n c
          (result, ⟨"then", a, .ok⟩ :: ran)
        | (c, .refused e) => refused (c.armNexts p) e "then" a (go n)
        | (c, out@(.poisoned _)) => ((c.armNexts p, out), [⟨"then", a, out⟩])
      | .some (.owned i w a) =>
        let reply := ownedReply c.sendRows i
        let c := { c with sendRows := disarm c.sendRows i, now := if c.now < w then w else c.now }
        match ownedThen p o c i a reply with
        | (c, .ok) =>
          let (result, ran) := go n c
          (result, ⟨"then", a, .ok⟩ :: ran)
        | (c, .refused e) => refused (c.armNexts p) e "then" a (go n)
        | (c, out@(.poisoned _)) => ((c.armNexts p, out), [⟨"then", a, out⟩])
      | .none =>
      match due c with
      | .none => finish c
      | .some (tm, i) =>
        if tm.change && !applyChanges && n + 1 < timerFireLimit then ((c, .ok), []) else
        let timers := c.timers.set i tm.fired
        let c := { c with timers, now := if tm.change && tm.next < c.now then c.now else tm.next }
        match timerCommit p o c tm with
        | (c, .ok) =>
          let (result, ran) := if tm.change && !applyChanges then ((c, .ok), []) else go n c
          (result, ⟨"task", tm.action, .ok⟩ :: ran)
        | (c, .refused e) => refused c e "task" tm.action (go n)
        | (c, out@(.poisoned _)) => ((c, out), [⟨"task", tm.action, out⟩])
  if t < c.now then ((c, .ok), []) else go timerFireLimit c

/-- Land the armed `then`s and queued sends at the current clock, without timers. -/
def land (p : Program) (o : Oracle) (c : Config) : (Config × Outcome) × List Ran :=
  let due (c : Config) : Option (Timer × Nat) :=
    (c.timers.zipIdx).foldl (fun best (tm, i) =>
      if tm.change && tm.next ≤ c.now then
        match best with
        | .none => some (tm, i)
        | .some (b, j) => if tm.precedes b then some (tm, i) else some (b, j)
      else best) none
  let pick (c : Config) := clockPick p c c.now ((due c).map (·.1.next))
  let rec go : Nat → Config → (Config × Outcome) × List Ran
    | 0, c =>
      match pick c with
      | .none => ((c, .ok), [])
      | .some _ => ((c, .refused (.refused "too many timer fires")), [])
    | n + 1, c =>
      if c.poisoned then ((c, .refused (.refused "poisoned")), []) else
      match pick c with
      | .some (.next m _) =>
        let c := { c with nexts := c.nexts.filter (·.1 != m) }
        match nextCommit p o c m with
        | (c, .ok) =>
          let (result, ran) := go n c
          (result, ⟨"queue", m, .ok⟩ :: ran)
        | (c, out) => ((c, out), [⟨"queue", m, out⟩])
      | .some (.andThen m _ a) =>
        let reply := armedReply c.armed m
        let c := { c with armed := c.armed.filter (·.1 != m) }
        match thenCommit p o c a (thenArgsOf p m) [] [] reply with
        | (c, .ok) =>
          let (result, ran) := go n c
          (result, ⟨"then", a, .ok⟩ :: ran)
        | (c, out) => ((c.armNexts p, out), [⟨"then", a, out⟩])
      | .some (.owned i _ a) =>
        let reply := ownedReply c.sendRows i
        let c := { c with sendRows := disarm c.sendRows i }
        match ownedThen p o c i a reply with
        | (c, .ok) =>
          let (result, ran) := go n c
          (result, ⟨"then", a, .ok⟩ :: ran)
        | (c, out) => ((c.armNexts p, out), [⟨"then", a, out⟩])
      | .none =>
        match due c with
        | .none => ((c, .ok), [])
        | .some (tm, i) =>
          if n + 1 < timerFireLimit then ((c, .ok), []) else
          let c := { c with timers := c.timers.set i tm.fired, now := if tm.change && tm.next < c.now then c.now else tm.next }
          let (c, out) := timerCommit p o c tm
          ((c, out), [⟨"task", tm.action, out⟩])
  go timerFireLimit c

/-- A commit's outcome uses the same reasons as the step's. -/
def Ran.line (r : Ran) : String :=
  let head := "ran " ++ r.kind ++ " " ++ r.action ++ " "
  match r.out with
  | .ok => head ++ "ok"
  | .refused e => head ++ "refused\n# " ++ why e
  | .poisoned e => head ++ "poisoned\n# " ++ why e

/-- The label, outcome and attempted commits, then (unless poisoned)
the state, commands issued since `commandsBefore`, module effects run since
`effectsBefore`, and view. -/
def lines (p : Program) (label : String) (c : Config) (out : Outcome) (commandsBefore : Nat)
    (ran : List Ran := []) (effectsBefore : Nat := 0) :
    List String :=
  let head := ["== " ++ label, outcome out] ++ ran.map Ran.line
  match out with
  | .poisoned _ => head
  | _ =>
    if c.poisoned then head else
    head ++
    -- A child's mutation has an answer per instance: its root slot holds
    -- none, and is not printed.
    ((c.slots.filter fun (x, _) => p.locale != .some x && x != Format.formatSlot &&
        !isOwnedMutation p x).map fun (x, v) =>
      "slot " ++ x ++ " " ++ value v) ++
    ((p.states.filter (·.persist)).filterMap fun st =>
      if (lookup st.name c.persistedRest).isSome then .some ("store " ++ st.name ++ " -")
      else (lookup st.name c.slots).map fun v => "store " ++ st.name ++ " " ++ value v) ++
    (p.derives.filterMap fun d => (lookup d.name c.settled.derives).map fun v =>
      "derive " ++ d.name ++ " " ++ value v) ++
    -- A child's resource has a value per instance, which the view shows.
    ((p.resources.filter (·.owner.isNone)).filterMap fun r => (lookup r.name c.settled.resources).map fun v =>
      "resource " ++ r.name ++ " " ++ value v) ++
    ((p.mutations.filter (·.queue)).map fun m =>
      "queued " ++ m.name ++ " " ++ toString ((c.queued.filter (·.1 == m.name)).length)) ++
    ((c.commands.drop commandsBefore).map fun (n, vs) =>
      "command " ++ n ++ String.join (vs.map (" " ++ value ·))) ++
    ((c.effects.drop effectsBefore).map fun (n, vs) =>
      "effect " ++ n ++ String.join (vs.map (" " ++ value ·))) ++
    viewLines c.view

/-- A host event, as a script names it. -/
inductive Event where
  | tap (target : String)
  | change (target : String) (text : String)
  | clock (ms : F64)
  /-- Any other event with an optional payload (`hover`, `key`, …). -/
  | other (target event : String) (payload : Option Value)
  deriving Inhabited

def Event.label : Event → String
  | .tap t => "tap " ++ quote t
  | .change t s => "type " ++ quote t ++ " " ++ quote s
  | .clock ms => "clock +" ++ Number.jsToString ms
  | .other t e _ => e ++ " " ++ quote t

/-- An event delivered at the current time, as every host delivers one (the
runner's `dispatch_at`, the web build's `on()`): the work already due by
`c.now` (a timer, a mutation's `then`, a queue's next send) fires first, then
the event, which runs even when that work refused. The outcome is the
event's when it failed, else the due work's; a poisoned advance ends the step
there. An event for an element the view lacks, or that it has no handler for,
advances nothing: a host attaches a listener only where one is declared, so
it cannot deliver it. A tap carries no time of its own, so the clock does not
move. -/
def dispatchAt (p : Program) (o : Oracle) (c : Config) (target event : String)
    (payload : Option Value) : Config × Outcome :=
  match findTestId target c.view with
  | .none => dispatch p o c target event payload
  | .some n =>
    if (n.handlers.find? (·.1 == event)).isNone then dispatch p o c target event payload else
    match advance p o c c.now true with
    | (c₁, .poisoned e) => (c₁, .poisoned e)
    | (c₁, o₁) =>
      match dispatch p o c₁ target event payload with
      | (c₂, .ok) => (c₂, o₁)
      | (c₂, o₂) => (c₂, o₂)

/-- What typing into `target` dispatches: `input` where the element has an
`input` handler, else `change`, as the hosts and `CompSem.cstep` deliver it. -/
def typed (c : Config) (target : String) : String :=
  if ((findTestId target c.view).map fun n => n.handlers.any (·.1 == "input")).getD false then
    "input"
  else "change"

def step (p : Program) (o : Oracle) (c : Config) : Event → Config × Outcome
  | .tap t => dispatchAt p o c t "press" .none
  | .change t s => dispatchAt p o c t (typed c t) (.some (.str s))
  | .clock ms => advance p o c (c.now + ms)
  | .other t e v => dispatchAt p o c t e v

/-- Host delivery with the due commits before the handler's. -/
def dispatchAtTrace (p : Program) (o : Oracle) (c : Config) (target event : String)
    (payload : Option Value) : (Config × Outcome) × List Ran :=
  match findTestId target c.view with
  | .none => dispatchTrace p o c target event payload
  | .some n =>
    if (n.handlers.find? (·.1 == event)).isNone then dispatchTrace p o c target event payload else
    match advanceTrace p o c c.now true with
    | ((c₁, .poisoned e), ran) => ((c₁, .poisoned e), ran)
    | ((c₁, o₁), due) =>
      let ((c₂, o₂), handler) := dispatchTrace p o c₁ target event payload
      ((c₂, match o₂ with | .ok => o₁ | _ => o₂), due ++ handler)

def stepTrace (p : Program) (o : Oracle) (c : Config) : Event → (Config × Outcome) × List Ran
  | .tap t => dispatchAtTrace p o c t "press" .none
  | .change t s => dispatchAtTrace p o c t (typed c t) (.some (.str s))
  | .clock ms => advanceTrace p o c (c.now + ms)
  | .other t e v => dispatchAtTrace p o c t e v

/-- The target, event and payload an input dispatches, chosen as it arrives. -/
def Event.dispatched (c : Config) : Event → Option (String × String × Option Value)
  | .tap t => .some (t, "press", .none)
  | .change t s => .some (t, typed c t, .some (.str s))
  | .clock _ => .none
  | .other t e v => .some (t, e, v)

/-- The work due at an input's arrival, traced, when the input reaches a
handler: `dispatchAt`'s advance, which the observation prints as its own
`due` step when it ran anything (LLP 1151 D1). -/
def arrival (p : Program) (o : Oracle) (c : Config) (ev : Event) :
    Option ((Config × Outcome) × List Ran) := do
  let (target, event, _) ← ev.dispatched c
  let n ← findTestId target c.view
  if (n.handlers.find? (·.1 == event)).isNone then .none
  else .some (advanceTrace p o c c.now true)

/-- The input after its due work: the handler at `c₁`, the configuration the
due work left; the outcome is the handler's when it failed, else the due
work's `o₁` (`dispatchAt`). `c` is the configuration the input arrived at. -/
def afterArrival (p : Program) (o : Oracle) (c c₁ : Config) (o₁ : Outcome) (ev : Event) :
    (Config × Outcome) × List Ran :=
  match ev.dispatched c with
  | .none => ((c₁, o₁), [])
  | .some (target, event, payload) =>
    let ((c₂, o₂), handler) := dispatchTrace p o c₁ target event payload
    ((c₂, match o₂ with | .ok => o₁ | _ => o₂), handler)

/-- The root-to-target path in the view that receives a keyboard event. -/
private def keyPath (id : String) : List VNode → Option (List VNode)
  | [] => .none
  | n@{ children, .. } :: rest =>
    if n.testId == .some id then .some [n] else
    match keyPath id children with
    | .some path => .some (n :: path)
    | .none => keyPath id rest

private def keyPhase (p : Program) (o : Oracle) (c : Config) (out : Outcome)
    (handlers : List (VNode × String)) (payload : List Value) : (Config × Outcome) × List Ran := Id.run do
  let mut current := c
  let mut status := out
  let mut ran := []
  for (node, event) in handlers do
    if current.poisoned then break
    if let .some (_, name, args) := node.handlers.find? (·.1 == event) then
      let arity := ((p.actions.find? (·.name == name)).map (·.params.length)).getD 0
      let before := current.commands.length
      let ((next, result), attempts) := runHandler p o current node name args (payload.take (arity - args.length))
      current := next
      ran := ran ++ attempts
      if let .ok := status then status := result
      if (current.commands.drop before).any (·.1 == "stopPropagation") then break
  return ((current, status), ran)

/-- A key's handlers at `ready`, the configuration the work due at its
arrival left, starting from that work's outcome `due`. -/
private def keyHandlers (p : Program) (o : Oracle) (ready : Config) (due : Outcome) (target key : String)
    (downInfo upInfo : Value) : (Config × Outcome) × List Ran :=
  let path := (keyPath target ready.view).getD (ready.view.take 1)
  let down := path.map (·, "keycapture") ++ path.reverse.map (·, "key")
  let ((pressed, status), downs) := keyPhase p o ready due down [.str key, downInfo]
  let up := (keyPath target pressed.view).getD (pressed.view.take 1)
  let (result, ups) := keyPhase p o pressed status (up.reverse.map (·, "keyup")) [.str key, upInfo]
  (result, downs ++ ups)

private def keyPress (p : Program) (o : Oracle) (c : Config) (target key : String) (downInfo upInfo : Value) :
    (Config × Outcome) × List Ran := Id.run do
  if (findTestId target c.view).isNone then
    return ((c, .refused (.refused s!"no element `{target}`")), [])
  let ((ready, due), timers) := advanceTrace p o c c.now true
  let (result, handlers) := keyHandlers p o ready due target key downInfo upInfo
  return (result, timers ++ handlers)

/-- Script delivery includes `land`; the event type used by the existing theorems stays unchanged. -/
inductive ScriptEvent where
  | tap (target : String)
  | change (target : String) (text : String)
  | clock (ms : F64)
  | other (target event : String) (payload : Option Value)
  | land
  | answerSource (source label : String) (calls : Oracle)
  | keyPress (target key label : String) (down up : Value)

/-- Replace the answers to this source. Other sources keep their answers and host facts. -/
def ScriptEvent.oracle (resources : List ResourceDecl) (o : Oracle) : ScriptEvent → Oracle
  | .answerSource source _ calls =>
    { o with answers := calls.answers ++ o.answers.filter (·.1 != source),
             facts := o.facts.filter fun (name, _) => !resources.any fun r => r.source == source && r.name == name }
  | _ => o

def ScriptEvent.event : ScriptEvent → Option Event
  | .tap t => .some (.tap t)
  | .change t s => .some (.change t s)
  | .clock ms => .some (.clock ms)
  | .other t e v => .some (.other t e v)
  | .land | .answerSource .. | .keyPress .. => .none

def ScriptEvent.label (e : ScriptEvent) : String :=
  match e with
  | .answerSource _ label _ | .keyPress _ _ label _ _ => label
  | _ => e.event.map Event.label |>.getD "land"

#guard ScriptEvent.land.label == "land"

def ScriptEvent.ofEvent : Event → ScriptEvent
  | .tap t => .tap t
  | .change t s => .change t s
  | .clock ms => .clock ms
  | .other t e v => .other t e v

-- Structural equality includes hidden scheduling state and compares F64 bits,
-- including NaNs and signed zeros; observation text alone omits that state.
deriving instance Repr for TabInfo
deriving instance Repr for Settled
deriving instance Repr for VNode
deriving instance Repr for Timer
deriving instance Repr for ArmedThen
deriving instance Repr for SendRow
deriving instance Repr for Config
deriving instance Repr for Outcome

/-- Check the complete result, including state the observation does not print. -/
def checkedLines (p : Program) (label : String) (result twin : Config × Outcome)
    (before : Nat) (ran : List Ran) (effectsBefore : Nat := 0) : List String :=
  if reprStr result == reprStr twin then lines p label result.1 result.2 before ran effectsBefore
  else ["== " ++ label, outcome result.2] ++ ran.map Ran.line ++ ["trace disagrees"]

#guard let c : Config := default
  (checkedLines default "clock +0" (c, .ok) ({ c with armed := [("m", ⟨0, none⟩)] }, .ok) 0 []).contains "trace disagrees"
#guard let c : Config := default
  (checkedLines default "tap" (c, .ok) (c, .refused (.refused "x")) 0 []).contains "trace disagrees"
#guard let c : Config := { (default : Config) with now := F64.ofBits 0x7ff8000000000000 }
  !(checkedLines default "land" (c, .ok) (c, .ok) 0 []).contains "trace disagrees"

/-- An `input` whose handlers are `events`, each calling the action of its name. -/
private def typingProgram (events : List String) : Program :=
  { states := [{ name := "text", ty := .string, init := .str "" }],
    actions := [
      { name := "input", params := [("value", .string)],
        body := [.assign "text" (.var "value")] },
      { name := "change", params := [("value", .string)],
        body := [.assign "text" (.str "changed")] }],
    view := [.element "column" [] [] [] [
      .element "input" [] [("testId", .str "field")]
        (events.map fun e => (e, e, [])) []]] }

-- Typing reaches an `input` handler first and a `change` handler without one,
-- in `step` (what LowerCheck replays) and its traced twin alike.
#guard [(["input"], "typed"), (["change"], "changed"), (["change", "input"], "typed")].all
  fun (handlers, expected) =>
    let p := typingProgram handlers
    let (c, _) := boot p {}
    let holds (r : Config × Outcome) := match r with
      | (c, .ok) => (lookup "text" c.slots).any (Value.same (.str expected))
      | _ => false
    holds (step p {} c (.change "field" "typed"))
      && holds (stepTrace p {} c (.change "field" "typed")).1

/-- One source announcement refreshes every live reader in one commit. A child instance
forgets the arguments of its own request, so its next render asks again. -/
def sourceChanged (p : Program) (o : Oracle) (c : Config) (source : String) :
    (Config × Outcome) × List Ran := Id.run do
  let reads := p.resources.filter fun r => r.source == source &&
    (r.owner.isNone || c.store.any fun (_, slots) => (lookup r.name slots).isSome)
  if reads.isEmpty then return ((c, .ok), [])
  let names := reads.map (·.name)
  let keys := names.map ownedArgs
  let store := c.store.map fun (id, slots) => (id, slots.filter fun (x, _) => !keys.contains x)
  let result := match update p o c.slots store c.now c.settled names c.view with
    | .error e => (c, Outcome.refused e)
    | .ok (st, rendered) =>
      let (view, live) := rendered.toOption.getD ([], [])
      match gateStep p c.slots st c.now c.timers live view with
      | .error e => (c, .refused e)
      | .ok timers =>
        match rendered with
        | .ok _ => (({ c with settled := st, store := live, view, timers }.unstall).armNexts p, .ok)
        | .error e => ({ c with settled := st, poisoned := true, queued := [], stalled := [], nexts := [] }, .poisoned e)
  return (result, [⟨"source", source, result.2⟩])

/-- Boot, then every script event. The originals own the state and outcome;
a traced twin that disagrees replaces the configuration with a failing line. -/
def runScript (p : Program) (o : Oracle) (events : List ScriptEvent) : List String := Id.run do
  let (c, out) := boot p o
  match out with
  | .ok => pure ()
  | _ => return ["== boot", outcome out]
  let mut acc := lines p "boot" c out 0
  let mut c := c
  let mut o := o
  for e in events do
    o := e.oracle p.resources o
    let mut before := c.commands.length
    let mut effectsBefore := c.effects.length
    -- The work due at an input's arrival, when it ran anything and did not
    -- poison, is its own step before the input's (LLP 1151 D1); `ready` is
    -- what it left.
    let arrived : Option ((Config × Outcome) × List Ran) := match e, e.event with
      | .keyPress target .., _ =>
        if (findTestId target c.view).isNone then .none else .some (advanceTrace p o c c.now true)
      | .tap _, .some ev | .change _ _, .some ev => arrival p o c ev
      | _, _ => .none
    let mut ready : Option (Config × Outcome) := .none
    if let .some ((c₁, o₁), due) := arrived then
      let result := advance p o c c.now true
      -- Due work that poisons ends the step as the input's, below.
      let poisoned := match result.2 with | .poisoned _ => true | _ => false
      if !due.isEmpty && !poisoned then
        acc := acc ++ checkedLines p "due" result (c₁, o₁) before due effectsBefore
        ready := .some (c₁, o₁)
        before := c₁.commands.length
        effectsBefore := c₁.effects.length
    let (label, result, twin, ran) := match e, e.event, ready with
      | .keyPress target key label down up, _, .some (c₁, o₁) =>
        let (result, ran) := keyHandlers p o c₁ o₁ target key down up
        (label, result, result, ran)
      | _, .some ev, .some (c₁, o₁) =>
        let (twin, ran) := afterArrival p o c c₁ o₁ ev
        (ev.label, step p o c ev, twin, ran)
      | .keyPress target key label down up, _, _ =>
        let (result, ran) := keyPress p o c target key down up
        (label, result, result, ran)
      | .answerSource source label _, _, _ =>
        let (result, ran) := sourceChanged p o c source
        (label, result, result, ran)
      | _, .some ev, _ =>
        let (twin, ran) := stepTrace p o c ev
        (ev.label, step p o c ev, twin, ran)
      | _, .none, _ =>
        let (result, ran) := land p o c
        (e.label, result, result, ran)
    let (c', out) := result
    acc := acc ++ checkedLines p label result twin before ran effectsBefore
    c := c'
    match out with
    | .poisoned _ => return acc
    | _ => pure ()
  return acc

/-- Observation of the event vocabulary used by component comparison and theorems. -/
def run (p : Program) (o : Oracle) (events : List Event) : List String :=
  runScript p o (events.map ScriptEvent.ofEvent)

end Contract.Observe
