/-
Focused checks for computed `after(expr, action)` delays on gated or keyed tasks
(LLP 1092 D8): type checking, clock-read refusal, arming/re-arming, refusal
rollback, non-evaluation while idle or unchanged, independent child instances,
and child component expansion.
-/
import Contract

namespace ComputedDelay

open Contract Components

private def delayProg (task : TaskDecl) (view : List Node := [])
    (fns : List FnDecl := []) (extraDerives : List DeriveDecl := []) : Program :=
  { fns,
    states := [
      { name := "armed", ty := .bool, init := .bool false },
      { name := "key", ty := .number, init := Expr.n 0 },
      { name := "delay", ty := .number, init := Expr.n 0 },
      { name := "denom", ty := .number, init := Expr.n 1 },
      { name := "trap", ty := .bool, init := .bool true },
      { name := "hits", ty := .number, init := Expr.n 0 }],
    derives := { name := "derivedDelay", ty := .number, body := .var "delay" } :: extraDerives,
    actions := [
      { name := "hit", params := [], body := [.assign "hits" (.binary .add (.var "hits") (Expr.n 1))] },
      { name := "set", params := [("a", .bool), ("k", .number), ("d", .number), ("q", .number), ("t", .bool)],
        body := [.assign "armed" (.var "a"), .assign "key" (.var "k"), .assign "delay" (.var "d"),
                 .assign "denom" (.var "q"), .assign "trap" (.var "t")] }],
    tasks := [task], view }

private def delayExpr : Expr :=
  .ternary (.var "trap") (.call "length" [.call "range" [Expr.n (-1)]])
    (.binary .div (.var "derivedDelay") (.var "denom"))

private def afterTask (ms : Expr) (gate key : Option Expr := .none)
    (owner : Option (Nat × Nat) := .none) (waitKind : Nat := 0) : TaskDecl :=
  { name := "t", kind := .after, ms, action := "hit", gate, key, owner, waitKind }

#guard check (delayProg (afterTask delayExpr (gate := .some (.var "armed"))))
#guard check (delayProg (afterTask delayExpr (key := .some (.var "key"))))
#guard check (delayProg (afterTask delayExpr (gate := .some (.var "armed")) (key := .some (.var "key"))))
#guard !check (delayProg { name := "t", kind := .every, ms := .var "delay", action := "hit", gate := .some (.var "armed") })
#guard !check (delayProg { name := "t", kind := .frame, ms := .var "delay", action := "hit", gate := .some (.var "armed") })
#guard !check (delayProg { name := "t", kind := .change, ms := .var "delay", action := "hit", key := .some (.var "key") })
#guard !check (delayProg (afterTask (.var "delay")))
#guard !check (delayProg (afterTask (.var "delay") (owner := .some (0, 0))) [.when 0 (.bool true) [] []])
#guard !check (delayProg (afterTask (.str "x") (gate := .some (.var "armed"))))
#guard !check (delayProg (afterTask (.str "x") (gate := .some (.var "armed")) (owner := .some (0, 0)))
  [.when 0 (.bool true) [] []])
#guard !check (delayProg (afterTask (.str "x") (gate := .some (.bool true)) (owner := .some (0, 1)))
  [.each 0 "item" .none (.list [Expr.n 1]) (.var "item") []])
-- Authored signed and out-of-range numeric literals are validated independently of `when`,
-- while computed negations and prop-substituted literals (`computedDelay := true`) remain computed.
#guard
  let closed := Option.some (.bool false)
  let openGate := Option.some (.bool true)
  let negOne : Expr := .unary .neg (Expr.n 1)
  let negZero : Expr := .unary .neg (Expr.n 0)
  !check (delayProg (afterTask negOne (gate := closed))) &&
  !check (delayProg (afterTask negZero (gate := closed))) &&
  !check (delayProg (afterTask (Expr.n 0) (gate := closed))) &&
  !check (delayProg (afterTask (Expr.n 1.5) (gate := closed))) &&
  !check (delayProg (afterTask (Expr.num (F64.ofNat 4294967296).toBits) (gate := closed))) &&
  !check (delayProg { name := "t", kind := .every, ms := negOne, action := "hit", gate := closed }) &&
  !check (delayProg (afterTask negOne (gate := closed) (owner := .some (0, 0))) [.when 0 (.bool false) [] []]) &&
  check (delayProg (afterTask (Expr.n 1) (gate := closed))) &&
  check (delayProg (afterTask (Expr.num maxDelayMs.toBits) (gate := closed))) &&
  check (delayProg (afterTask (.unary .neg (.var "delay")) (gate := closed))) &&
  -- Flat program with `computedDelay := true` and substituted `ms := .num 0` (as `contract lean` emits
  -- for `Child(ms=0)`): passes `check` and refuses arming at boot rather than arming at deadline 0.
  let flatZero := delayProg { afterTask (Expr.n 0) (gate := openGate) with computedDelay := true }
  check flatZero &&
    match (boot flatZero {}).2 with
    | .refused (.refused m) => m == "a task's delay must be a whole number of milliseconds from 1 to 4294967295"
    | _ => false

-- Clock reads in computed delays are refused directly, through derives or fns, in owned tasks,
-- and through view bindings (`match`, `each`, and nested bindings) whose source reads the clock,
-- while a clean view binding or user `fn` shadowing a clock read is allowed.
#guard
  let nowFn : FnDecl := { name := "nowMs", params := [], ret := .number, body := .call "performanceNow" [] }
  let nowDrv : DeriveDecl := { name := "clk", ty := .number, body := .binary .add (.call "nowMs" []) (Expr.n 1) }
  let idFn : FnDecl := { name := "id", params := [("x", .number)], ret := .number, body := .var "x" }
  let shadowFn : FnDecl := { name := "performanceNow", params := [], ret := .number, body := Expr.n 10 }
  let g := .some (.var "armed")
  let nowPlus : Expr := .binary .add (.call "performanceNow" []) (Expr.n 250)
  !check (delayProg (afterTask nowPlus (gate := g))) &&
  !check (delayProg (afterTask (.call "nowMs" []) (gate := g)) [] [nowFn]) &&
  !check (delayProg (afterTask (.var "clk") (gate := g)) [] [nowFn] [nowDrv]) &&
  !check (delayProg (afterTask (.var "clk") (gate := g) (owner := .some (0, 0)))
    [.when 0 (.bool true) [] []] [nowFn] [nowDrv]) &&
  !check (delayProg (afterTask (.var "ms") (gate := g) (owner := .some (0, 0)))
    [.matchN 0 (.some nowPlus) "ms" [] []]) &&
  !check (delayProg (afterTask (.call "id" [.var "ms"]) (gate := g) (owner := .some (0, 0)))
    [.matchN 0 (.some nowPlus) "ms" [] []] [idFn]) &&
  !check (delayProg (afterTask (.var "b") (gate := g) (owner := .some (1, 0)))
    [.matchN 0 (.some nowPlus) "a" [.matchN 1 (.some (.binary .add (.var "a") (Expr.n 1))) "b" [] []] []]) &&
  !check (delayProg (afterTask (.var "ms") (gate := g) (owner := .some (0, 0)))
    [.each 0 "ms" .none (.list [nowPlus]) (.var "ms") []]) &&
  -- Expansion of `match some(performanceNow() + 250) { case some(ms) => Child(ms=ms) }` is rejected too.
  (match Expand.expand {
      root := {
        name := "App",
        actions := [{ name := "hit", params := [], body := [] }],
        view := [.matchN 0 (.some nowPlus) "ms"
          [.use 1 "Child" [("ms", .var "ms"), ("onHit", .var "hit")] []] []] },
      components := [{
        name := "Child",
        props := [{ name := "ms", ty := .number }, { name := "onHit", ty := .unknown, action := true }],
        actions := [{ name := "run", params := [], body := [.command "onHit" []] }],
        tasks := [{ name := "t", kind := .after, ms := .var "ms", action := "run", gate := .some (.bool true) }] }] } with
    | .ok p => !check p
    | .error _ => false) &&
  check (delayProg (afterTask (.call "performanceNow" []) (gate := g)) [] [shadowFn]) &&
  check (delayProg (afterTask (.var "clk") (gate := g) (owner := .some (0, 0)))
    [.matchN 0 (.some (Expr.n 10)) "clk" [] []] [nowFn] [nowDrv]) &&
  check (delayProg (afterTask (.var "ms") (gate := g) (owner := .some (1, 0)))
    [.matchN 0 (.some nowPlus) "ms" [.matchN 1 (.some (Expr.n 100)) "ms" [] []] []]) &&
  check (delayProg (afterTask (Expr.n 100) (gate := g) (owner := .some (0, 1)))
    [.matchN 0 (.some nowPlus) "ms" [] []]) &&
  -- Selecting an independent field of a matched record is allowed; selecting its clock field is not.
  let rowShape : Shape := { name := "Row", fields := [{ name := "ms", ty := .number }, { name := "stamp", ty := .number }] }
  let rowSubj : Expr := .some (.record "Row" .none [("ms", Expr.n 250), ("stamp", .call "performanceNow" [])])
  let rowMatch : List Node := [.matchN 0 rowSubj "r" [] []]
  let mkRowProg (delay : Expr) : Program :=
    { delayProg (afterTask delay (gate := g) (owner := .some (0, 0))) rowMatch with shapes := [rowShape] }
  check (mkRowProg (.member (.var "r") "ms")) &&
  !check (mkRowProg (.member (.var "r") "stamp")) &&
  !check { delayProg (afterTask (.member (.var "r") "ms") (gate := g) (owner := .some (0, 0)))
    [.matchN 0 (.ternary (.binary .gt (.call "performanceNow" []) (Expr.n 0))
      (.some (.record "Row" .none [("ms", Expr.n 250), ("stamp", Expr.n 0)])) .none) "r" [] []]
    with shapes := [rowShape] }

#guard
  let p := delayProg (afterTask delayExpr (gate := .some (.var "armed")) (key := .some (.var "key")))
  let (c0, o0) := boot p {}
  let ok (o : Outcome) := match o with | .ok => true | _ => false
  let refused (o : Outcome) := match o with | .refused _ => true | _ => false
  let numAt (c : Config) (x : String) : F64 := match lookup x c.slots with | .some (.num f) => f | _ => F64.nan
  -- Boot with gate=false skips `delayExpr` even while `trap=true` and `delay=0`.
  let (c1, o1) := runAction p {} c0 "set" [.bool true, .num 1, .num 250, .num 1, .bool false] []
  -- Changing `delay` and enabling `trap` while armed with the same key moves nothing.
  let (c2, o2) := runAction p {} c1 "set" [.bool true, .num 1, .num 999, .num 0, .bool true] []
  -- Key change re-arms with the new delay; advancing to the deadline fires once.
  let (c3, o3) := runAction p {} { c2 with now := 100 } "set" [.bool true, .num 2, .num 500, .num 1, .bool false] []
  let (c4, o4) := advance p {} c3 600
  -- Disarming skips the trapping delay; reopening accepts the boundary delays 1 and 4294967295.
  let (c5, o5) := runAction p {} c4 "set" [.bool false, .num 2, .num 0, .num 0, .bool true] []
  let (c6, o6) := runAction p {} c5 "set" [.bool true, .num 2, .num 1, .num 1, .bool false] []
  let (c7, o7) := runAction p {} c6 "set" [.bool true, .num 3, .num maxDelayMs, .num 1, .bool false] []
  -- Invalid (0, -0, -1, 0.5, 1.5, NaN, +Inf, -Inf, 4294967296) and trapping delays refuse
  -- both `gateStep` and `runAction` inside `gateDelay`, rolling back timers and slots.
  let bads : List (F64 × F64 × Bool) := [
    (0, 1, false), (F64.ofBits 0x8000000000000000, 1, false), (F64.neg 1, 1, false),
    (1, 2, false), (3, 2, false), (0, 0, false), (1, 0, false), (F64.neg 1, 0, false),
    (F64.ofNat 4294967296, 1, false), (10, 1, true)]
  let badsOk := bads.all fun (d, q, tr) =>
    let (cr, or_) := runAction p {} c1 "set" [.bool true, .num 9, .num d, .num q, .bool tr] []
    let gs := gateStep p [("armed", .bool true), ("key", .num 9), ("delay", .num d),
        ("denom", .num q), ("trap", .bool tr), ("hits", .num 0)]
      { derives := [("derivedDelay", .num d)] } 0 c1.timers
    let gsRefused := match gs with | .error (.refused _) => true | _ => false
    refused or_ && gsRefused && reprStr cr.timers == reprStr c1.timers && numAt cr "key" == 1
  -- Non-number delay values refuse directly in `gateStep` rather than failing with `.type`.
  let nonNumOk := [Expr.str "x", Expr.bool true, Expr.none].all fun bad =>
    let pb := delayProg (afterTask bad (gate := .some (.bool true)))
    match startTimers pb [] with
    | .ok ts => match gateStep pb [] {} 0 ts with
      | .error (.refused m) => m == "a task's delay must be a whole number of milliseconds from 1 to 4294967295"
      | _ => false
    | .error _ => false
  -- `wait=frame` rounds the evaluated deadline to the next virtual frame; an owned delay's
  -- `.unsupported` error stays `.unsupported` rather than turning into `.refused`.
  let pf := delayProg (afterTask (.var "delay") (gate := .some (.var "armed")) (waitKind := 1))
  let (cf0, _) := boot pf {}
  let (cf1, of1) := runAction pf {} cf0 "set" [.bool true, .num 0, .num 10, .num 1, .bool false] []
  let pu := delayProg (afterTask (.call "length" [.call "toUpperCase" [.str "a"]])
      (gate := .some (.bool true)) (owner := .some (0, 0))) [.when 0 (.bool true) [] []]
  let (_, ou) := boot pu {}
  let unsup := check pu && match ou with | .refused (.unsupported _) => true | _ => false
  let t1 := c1.timers[0]?; let t2 := c2.timers[0]?; let t3 := c3.timers[0]?
  let t5 := c5.timers[0]?; let t6 := c6.timers[0]?; let t7 := c7.timers[0]?; let tf := cf1.timers[0]?
  ok o0 && ok o1 && ok o2 && ok o3 && ok o4 && ok o5 && ok o6 && ok o7 && ok of1 &&
    badsOk && nonNumOk && unsup &&
    t1.any (fun t => t.armed && t.interval == 250 && t.next == 250) &&
    t2.any (fun t => t.armed && t.interval == 250 && t.next == 250) &&
    t3.any (fun t => t.armed && t.interval == 500 && t.next == 600) &&
    numAt c4 "hits" == 1 &&
    t5.any (fun t => !t.armed && t.next.isInf) &&
    t6.any (fun t => t.armed && t.interval == 1 && t.next == 601) &&
    t7.any (fun t => t.armed && t.interval == maxDelayMs && t.next == 600 + maxDelayMs) &&
    tf.any (fun t => t.armed && t.interval == 10 && t.nominal == 10 && t.next == frameAtOrAfter 10)

#guard
  -- Two router-stack entries, each a screen owning one instance of the task (the
  -- compiler refuses a task owner under a `for` over data, `type-child-resource`),
  -- keep independent deadlines and intervals for their different computed delays.
  let byEntry : Expr := .ternary
    (.binary .eq (.member (.member (.var "e") "params") "id") (.str "a")) (Expr.n 100) (Expr.n 250)
  let p : Program := {
    shapes := [
      { name := "Entry", fields := [
          { name := "id", ty := .number }, { name := "name", ty := .string },
          { name := "url", ty := .string }, { name := "tab", ty := .string },
          { name := "params", ty := .record "Params" }, { name := "fragment", ty := .string }] },
      { name := "Params", fields := [{ name := "id", ty := .string }] },
      { name := "Router", fields := [
          { name := "tab", ty := .string }, { name := "tabs", ty := .list (.record "Tab") },
          { name := "next", ty := .number }] },
      { name := "Tab", fields := [
          { name := "name", ty := .string }, { name := "stack", ty := .list (.record "Entry") }] }],
    states := [
      { name := "nav", ty := .record "Router", init := .none },
      { name := "ver", ty := .number, init := Expr.n 1 },
      { name := "offset", ty := .number, init := Expr.n 0 },
      { name := "total", ty := .number, init := Expr.n 0 }],
    actions := [
      { name := "open", params := [("id", .string)],
        body := [.assign "nav" (.call "push" [.var "nav", .call "path" [.str "retry", .var "id"]])] },
      { name := "hit", params := [("ms", .number)],
        body := [.assign "total" (.binary .add (.var "total") (.var "ms"))] },
      { name := "shift", params := [], body := [.assign "offset" (Expr.n 999)] }],
    tasks := [{
      name := "child", owner := .some (1, 0), args := [byEntry], kind := .after,
      ms := .binary .add byEntry (.var "offset"), action := "hit",
      gate := .some (.bool true), key := .some (.var "ver") }],
    view := [.each 0 "e" .none (.call "stack" [.var "nav"]) (.member (.var "e") "id") [
      .when 1 (.binary .eq (.member (.var "e") "name") (.str "retry")) [] []]],
    routes := [{ name := "home", pattern := "/" }, { name := "retry", pattern := "/retry/:id" }],
    router := .some "nav" }
  let (c0, o0) := boot p {}
  let (ca, oa) := runAction p {} c0 "open" [.str "a"] []
  let (cb, ob) := runAction p {} ca "open" [.str "b"] []
  let (c1, o1) := runAction p {} cb "shift" [] []
  let (c2, o2) := advance p {} c1 100
  let (c3, o3) := advance p {} c2 249
  let (c4, o4) := advance p {} c3 250
  let ok (o : Outcome) := match o with | .ok => true | _ => false
  let total (c : Config) : F64 := match lookup "total" c.slots with | .some (.num f) => f | _ => F64.nan
  let insts := (c1.timers[0]?.map (·.instances)).getD []
  check p && ok o0 && ok oa && ok ob && ok o1 && ok o2 && ok o3 && ok o4 &&
    insts.length == 2 &&
    (insts.map fun (_, s) => (s.interval == 100 && s.next == 100) || (s.interval == 250 && s.next == 250)).all id &&
    c1.timers[0]?.any (fun t => t.interval == 100 && t.next == 100) &&
    total c2 == 100 &&
    c2.timers[0]?.any (fun t => t.interval == 250 && t.next == 250) &&
    total c3 == 100 && total c4 == 350

-- Child expansion resolves a derive read only by `t.ms`, keeps `computedDelay`
-- when a prop substitutes to a literal (so `Child(ms=0)` refuses on arming),
-- resolves a call naming a child action to that action, and does not substitute
-- ineligible tasks (`every` or ungated/unkeyed `after`).
#guard
  let mk (arg : Expr) (kind : TaskKind) (gate : Option Expr) (useDerive : Bool) : CProgram := {
    root := {
      name := "App",
      states := [{ name := "base", ty := .number, init := Expr.n 50 }],
      view := [.when 0 (.bool true) [.use 1 "Delayed" [("ms", arg)] []] []] },
    components := [{
      name := "Delayed",
      props := [{ name := "ms", ty := .number }],
      states := [{ name := "scale", ty := .number, init := Expr.n 2 }],
      derives := if useDerive then
          [{ name := "computed", ty := .number, body := .binary .mul (.var "ms") (.var "scale") }]
        else [],
      actions := [{ name := "done", params := [], body := [] }],
      tasks := [{ name := "go", kind, ms := if useDerive then .var "computed" else .var "ms",
                  action := "done", gate }] }] }
  let deriveOk := match Expand.expand (mk (.var "base") .after (.some (.bool true)) true) with
    | .ok p => check p && match p.tasks with
      | [t] => t.computedDelay && t.owner == .some (1, 0) &&
          reprStr t.ms == reprStr (Expr.binary .mul (.var "base") (.var "scale#1"))
      | _ => false
    | .error _ => false
  let zeroRefused := match Expand.expand (mk (Expr.n 0) .after (.some (.bool true)) false) with
    | .ok p => check p && (p.tasks.all (·.computedDelay)) &&
        match (boot p {}).2 with
        | .refused (.refused m) => m == "a task's delay must be a whole number of milliseconds from 1 to 4294967295"
        | _ => false
    | .error _ => false
  let zeroIdle := match Expand.expand (mk (Expr.n 0) .after (.some (.bool false)) false) with
    | .ok p => check p && match (boot p {}).2 with | .ok => true | _ => false
    | .error _ => false
  -- Signed literal `-1` passed as a prop stays computed (idle boot ok, arming refuses);
  -- authored `-1` inside the child is rejected by `check` even under `when false`.
  let negPropOk := match Expand.expand (mk (.unary .neg (Expr.n 1)) .after (.some (.bool false)) false) with
    | .ok p => check p && (p.tasks.all (·.computedDelay)) && match (boot p {}).2 with | .ok => true | _ => false
    | .error _ => false
  let negAuthoredBad := match Expand.expand {
      root := { name := "App", view := [.use 0 "BadLit" [] []] },
      components := [{
        name := "BadLit",
        actions := [{ name := "done", params := [], body := [] }],
        tasks := [{ name := "t", kind := .after, ms := .unary .neg (Expr.n 1),
                    action := "done", gate := .some (.bool false) }] }] } with
    | .ok p => !check p
    | .error _ => true
  let badOk := [mk (Expr.n 250) .every (.some (.bool true)) false,
      mk (Expr.n 250) .after .none false].all fun cp =>
    match Expand.expand cp with | .ok p => !check p | .error _ => true
  -- App `fn hit` beside a child `action hit`: `hit(ms)` is the child's action, as
  -- `use_node.rs` substitutes it, so `after(hit(ms), hit)` is refused directly, through
  -- a derive, and as the flat program the compiler emits (`hit#1(25)`), as the
  -- compiler refuses it (`type-task-delay`). At the root, or under a binder named
  -- `hit` (`match some(1) { case some(hit) => hit(ms), … }`), it is the `fn`: 50 ms.
  let fnShadow (viaDerive : Bool) : CProgram := {
    fns := [{ name := "hit", params := [("x", .number)], ret := .number,
              body := .binary .mul (.var "x") (Expr.n 2) }],
    root := {
      name := "App",
      view := [.when 0 (.bool true) [.use 1 "Child" [("ms", Expr.n 25)] []] []] },
    components := [{
      name := "Child",
      props := [{ name := "ms", ty := .number }],
      states := [{ name := "n", ty := .number, init := Expr.n 0 }],
      derives := if viaDerive then
          [{ name := "d", ty := .number, body := .call "hit" [.var "ms"] }]
        else [],
      actions := [{ name := "hit", params := [], body := [.assign "n" (.binary .add (.var "n") (Expr.n 1))] }],
      tasks := [{ name := "t", kind := .after,
                  ms := if viaDerive then .var "d" else .call "hit" [.var "ms"],
                  action := "hit", gate := .some (.bool true) }] }] }
  let numAt (c : Config) (x : String) : F64 := match lookup x c.slots with | .some (.num f) => f | _ => F64.nan
  let ok (o : Outcome) := match o with | .ok => true | _ => false
  let flatLiftedCall : Program := {
    fns := [{ name := "hit", params := [("x", .number)], ret := .number,
              body := .binary .mul (.var "x") (Expr.n 2) }],
    states := [{ name := "n#1", ty := .number, init := Expr.n 0 }],
    actions := [{ name := "hit#1", params := [], body := [.assign "n#1" (.binary .add (.var "n#1") (Expr.n 1))] }],
    tasks := [{ name := "t#1", kind := .after, ms := .call "hit#1" [Expr.n 25], computedDelay := true,
                action := "hit#1", gate := .some (.bool true) }] }
  let rootFnSameAsAction : Program := {
    fns := [{ name := "hit", params := [("x", .number)], ret := .number,
              body := .binary .mul (.var "x") (Expr.n 2) }],
    states := [{ name := "ms", ty := .number, init := Expr.n 25 }, { name := "n", ty := .number, init := Expr.n 0 }],
    actions := [{ name := "hit", params := [], body := [.assign "n" (.binary .add (.var "n") (Expr.n 1))] }],
    tasks := [{ name := "t", kind := .after, ms := .call "hit" [.var "ms"], action := "hit",
                gate := .some (.bool true) }] }
  let binderShadow : CProgram := {
    fns := [{ name := "hit", params := [("x", .number)], ret := .number,
              body := .binary .mul (.var "x") (Expr.n 2) }],
    root := { name := "App", view := [.use 0 "Child" [("ms", Expr.n 25)] []] },
    components := [{
      name := "Child",
      props := [{ name := "ms", ty := .number }],
      states := [{ name := "n", ty := .number, init := Expr.n 0 }],
      actions := [{ name := "hit", params := [], body := [.assign "n" (.binary .add (.var "n") (Expr.n 1))] }],
      tasks := [{ name := "t", kind := .after,
                  ms := .matchOpt (.some (Expr.n 1)) "hit" (.call "hit" [.var "ms"]) (Expr.n 0),
                  action := "hit", gate := .some (.bool true) }] }] }
  let deriveViewShadow : CProgram := {
    fns := [{ name := "hit", params := [("x", .number)], ret := .number,
              body := .binary .mul (.var "x") (Expr.n 2) }],
    root := { name := "App", view := [.use 0 "Child" [("ms", Expr.n 25)] []] },
    components := [{
      name := "Child",
      props := [{ name := "ms", ty := .number }],
      states := [{ name := "n", ty := .number, init := Expr.n 0 }],
      derives := [{ name := "d", ty := .number, body := .call "hit" [.var "ms"] }],
      actions := [{ name := "hit", params := [], body := [.assign "n" (.binary .add (.var "n") (Expr.n 1))] }],
      view := [.element "text" [.template [.var "d"]] [] [] []] }] }
  let shadowOk := [false, true].all (fun viaDerive =>
      match Expand.expand (fnShadow viaDerive) with | .error _ => true | .ok _ => false) &&
    !check flatLiftedCall &&
    (match Expand.expand deriveViewShadow with | .ok p => !check p | .error _ => true) &&
    (check rootFnSameAsAction &&
      match boot rootFnSameAsAction {} with
      | (c, .ok) => c.timers[0]?.any (fun tm => tm.armed && tm.interval == 50 && tm.next == 50)
      | _ => false) &&
    match Expand.expand binderShadow with
    | .ok p => check p && match boot p {} with
      | (c, .ok) => c.timers[0]?.any (fun tm => tm.armed && tm.interval == 50 && tm.next == 50)
      | _ => false
    | .error _ => false
  -- Top-level `fn backoff` does not block lifting a curried handler `press=backoff(3)`
  -- when expressions do not call `backoff`.
  let fnHandlerShadow : CProgram := {
    fns := [{ name := "backoff", params := [("x", .number)], ret := .number,
              body := .binary .mul (.var "x") (Expr.n 50) }],
    root := { name := "App", view := [.use 0 "Retry" [] []] },
    components := [{
      name := "Retry",
      states := [
        { name := "scale", ty := .number, init := Expr.n 2 },
        { name := "pressed", ty := .number, init := Expr.n 0 }],
      derives := [{ name := "d", ty := .number, body := .binary .mul (.var "scale") (Expr.n 50) }],
      actions := [
        { name := "backoff", params := [("v", .number)], body := [.assign "pressed" (.var "v")] },
        { name := "noop", params := [], body := [] }],
      tasks := [{ name := "t", kind := .after, ms := .var "d", action := "noop", gate := .some (.bool true) }],
      view := [.element "button" [] [("testId", .str "go")] [("press", "backoff", [Expr.n 3])] []] }] }
  let fnHandlerOk := match Expand.expand fnHandlerShadow with
    | .ok p =>
      let (c0, o0) := boot p {}
      let (c1, o1) := dispatch p {} c0 "go" "press" .none
      check p && ok o0 && ok o1 &&
        c0.timers[0]?.any (fun tm => tm.armed && tm.interval == 100 && tm.next == 100) &&
        numAt c1 "pressed#1" == 3
    | .error _ => false
  -- Child actions and action props/injects are resolved in the child's scope before
  -- parent substitution: `action max`, `prop max: action`, and `prop handler: action`
  -- bound to a parent `action max` (directly, through a derive, bare, or under a
  -- shadowing binder reading a derive) are all rejected as action-valued delays,
  -- while a local binder shadowing `handler` directly stays numeric.
  let actionShadowBuiltin (viaDerive : Bool) : CProgram := {
    root := { name := "App", view := [.use 0 "Shadow" [] []] },
    components := [{
      name := "Shadow",
      derives := if viaDerive then
          [{ name := "d", ty := .number, body := .call "max" [Expr.n 2, Expr.n 5] }]
        else [],
      actions := [
        { name := "max", params := [("x", .number), ("y", .number)], body := [] },
        { name := "done", params := [], body := [] }],
      tasks := [{ name := "t", kind := .after,
                  ms := if viaDerive then .var "d" else .call "max" [Expr.n 2, Expr.n 5],
                  action := "done", gate := .some (.bool true) }] }] }
  let actionPropDelay (propName parentAct : String) (viaDerive : Bool)
      (msBody : Expr := .call propName [Expr.n 2, Expr.n 5]) : CProgram := {
    root := {
      name := "App",
      actions := [{ name := parentAct, params := [("x", .number), ("y", .number)], body := [] }],
      view := [.use 0 "ShadowProp" [(propName, .var parentAct)] []] },
    components := [{
      name := "ShadowProp",
      props := [{ name := propName, ty := .unknown, action := true }],
      derives := if viaDerive then [{ name := "d", ty := .number, body := msBody }] else [],
      actions := [{ name := "done", params := [], body := [] }],
      tasks := [{ name := "t", kind := .after,
                  ms := if viaDerive then .var "d" else msBody,
                  action := "done", gate := .some (.bool true) }] }] }
  let actionCaptureCase : CProgram := {
    root := {
      name := "App",
      actions := [{ name := "max", params := [("x", .number), ("y", .number)], body := [] }],
      view := [.use 0 "ShadowProp" [("handler", .var "max")] []] },
    components := [{
      name := "ShadowProp",
      props := [{ name := "handler", ty := .unknown, action := true }],
      derives := [{ name := "d", ty := .number, body := .call "handler" [Expr.n 2, Expr.n 5] }],
      actions := [{ name := "done", params := [], body := [] }],
      tasks := [{ name := "t", kind := .after,
                  ms := .matchOpt (.some (Expr.n 10)) "handler" (.var "d") (Expr.n 20),
                  action := "done", gate := .some (.bool true) }] }] }
  let localShadowBound : CProgram := actionPropDelay "handler" "max" false
    (.matchOpt (.some (Expr.n 10)) "handler" (.var "handler") (Expr.n 20))
  let isErr : Except String Program → Bool | .error _ => true | .ok _ => false
  let actionShadowOk := [false, true].all (fun viaDerive =>
      isErr (Expand.expand (actionShadowBuiltin viaDerive)) &&
      isErr (Expand.expand (actionPropDelay "max" "rootMax" viaDerive)) &&
      isErr (Expand.expand (actionPropDelay "handler" "max" viaDerive)) &&
      isErr (Expand.expand (actionPropDelay "handler" "max" viaDerive (.var "handler")))) &&
    isErr (Expand.expand actionCaptureCase) &&
    match Expand.expand localShadowBound with
    | .ok p =>
      let (c0, o0) := boot p {}
      check p && ok o0 && c0.timers[0]?.any (fun tm => tm.armed && tm.interval == 10 && tm.next == 10)
    | .error _ => false
  deriveOk && zeroRefused && zeroIdle && negPropOk && negAuthoredBad && badOk && shadowOk && fnHandlerOk && actionShadowOk

-- A child timer callback only captures props read by the callback or its callees,
-- so a trapping delay expression stays on the arming path and does not refuse firing.
#guard
  let trappingMs : Expr :=
    .call "length" [.call "range" [.ternary (.var "trap") (Expr.n (-1)) (Expr.n 25)]]
  let ok (o : Outcome) := match o with | .ok => true | _ => false
  let numAt (c : Config) (x : String) : F64 := match lookup x c.slots with | .some (.num f) => f | _ => F64.nan
  -- Direct callback (`done` calls action prop `onDone`, does not read `ms`) and
  -- transitive callee (`done` calls `helper` which reads `step`, neither reads `ms`,
  -- while sibling action `readMs` still reads `ms` on button press).
  let child : CProgram := {
    root := {
      name := "App",
      states := [
        { name := "trap", ty := .bool, init := .bool false },
        { name := "count", ty := .number, init := Expr.n 0 }],
      actions := [
        { name := "setTrap", params := [], body := [.assign "trap" (.bool true)] },
        { name := "add", params := [("n", .number)],
          body := [.assign "count" (.binary .add (.var "count") (.var "n"))] }],
      view := [.use 0 "Child" [
        ("ms", trappingMs), ("step", Expr.n 4), ("onDone", .var "add")] []] },
    components := [{
      name := "Child",
      props := [
        { name := "ms", ty := .number },
        { name := "step", ty := .number },
        { name := "onDone", ty := .unknown, action := true }],
      states := [{ name := "seenMs", ty := .number, init := Expr.n 0 }],
      actions := [
        { name := "helper", params := [], body := [.command "onDone" [.var "step"]] },
        { name := "done", params := [], body := [.command "helper" []] },
        { name := "readMs", params := [], body := [.assign "seenMs" (.var "ms")] }],
      tasks := [{ name := "t", kind := .after, ms := .var "ms", action := "done", gate := .some (.bool true) }],
      view := [.element "button" [] [("testId", .str "read")] [("press", "readMs", [])] []] }] }
  let directAndCalleeOk := match Expand.expand child with
    | .ok p =>
      let (c0, o0) := boot p {}
      let (c1, o1) := dispatch p {} c0 "read" "press" .none
      let (c2, o2) := runAction p {} c1 "setTrap" [] []
      let (c3, o3) := advance p {} c2 25
      let argsLen := match p.tasks with | [t] => t.args.length | _ => 99
      check p && argsLen == 1 && ok o0 && ok o1 && ok o2 && ok o3 &&
        numAt c1 "seenMs#1" == 25 && numAt c3 "count" == 4
    | .error _ => false
  -- Outer wrapper forwarding `ms` and passing its own action (which does not read `ms`) to `Inner`.
  let forwarded : CProgram := {
    root := {
      name := "App",
      states := [{ name := "trap", ty := .bool, init := .bool false }],
      actions := [{ name := "setTrap", params := [], body := [.assign "trap" (.bool true)] }],
      view := [.use 0 "Outer" [("ms", trappingMs)] []] },
    components := [
      { name := "Outer",
        props := [{ name := "ms", ty := .number }],
        states := [{ name := "hits", ty := .number, init := Expr.n 0 }],
        actions := [{ name := "bump", params := [],
                      body := [.assign "hits" (.binary .add (.var "hits") (Expr.n 1))] }],
        view := [.use 0 "Inner" [("ms", .var "ms"), ("onDone", .var "bump")] []] },
      { name := "Inner",
        props := [{ name := "ms", ty := .number }, { name := "onDone", ty := .unknown, action := true }],
        actions := [{ name := "done", params := [], body := [.command "onDone" []] }],
        tasks := [{ name := "t", kind := .after, ms := .var "ms", action := "done", gate := .some (.bool true) }] }] }
  let forwardedOk := match Expand.expand forwarded with
    | .ok p =>
      let (c0, o0) := boot p {}
      let (c1, o1) := runAction p {} c0 "setTrap" [] []
      let (c2, o2) := advance p {} c1 25
      check p && ok o0 && ok o1 && ok o2 && numAt c2 "hits#1" == 1
    | .error _ => false
  -- A child callback calling an action prop bound to a root action (`onDone=bumpRoot`)
  -- calls it with no child captures prepended, so the timer fires without reading `ms`.
  let rootCall : CProgram := {
    root := {
      name := "App",
      states := [
        { name := "trap", ty := .bool, init := .bool false },
        { name := "hits", ty := .number, init := Expr.n 0 }],
      actions := [
        { name := "setTrap", params := [], body := [.assign "trap" (.bool true)] },
        { name := "bumpRoot", params := [],
          body := [.assign "hits" (.binary .add (.var "hits") (Expr.n 1))] }],
      view := [.use 0 "Child" [("ms", trappingMs), ("onDone", .var "bumpRoot")] []] },
    components := [{
      name := "Child",
      props := [{ name := "ms", ty := .number }, { name := "onDone", ty := .unknown, action := true }],
      actions := [{ name := "done", params := [], body := [.command "onDone" []] }],
      tasks := [{ name := "t", kind := .after, ms := .var "ms", action := "done", gate := .some (.bool true) }] }] }
  let rootCallOk := match Expand.expand rootCall with
    | .ok p =>
      let (c0, o0) := boot p {}
      let (c1, o1) := runAction p {} c0 "setTrap" [] []
      let (c2, o2) := advance p {} c1 25
      let argsLen := match p.tasks with | [t] => t.args.length | _ => 99
      check p && argsLen == 0 && ok o0 && ok o1 && ok o2 && numAt c1 "hits" == 0 && numAt c2 "hits" == 1
    | .error _ => false
  directAndCalleeOk && forwardedOk && rootCallOk

-- Each lifted action captures only the props it reads, whatever its instance
-- encloses (expo/exact#3935): an unread trapping prop refuses no press, in a
-- `slot` instance with or without a computed-delay child in its fill.
#guard
  let trappingMs : Expr :=
    .call "length" [.call "range" [.ternary (.var "trap") (Expr.n (-1)) (Expr.n 25)]]
  let ok (o : Outcome) := match o with | .ok => true | _ => false
  let numAt (c : Config) (x : String) : F64 := match lookup x c.slots with | .some (.num f) => f | _ => F64.nan
  let pressing (name : String) (slot : Bool) (more : List CNode) : CComponent := {
    name, slot,
    props := [{ name := "id", ty := .string }, { name := "ms", ty := .number }, { name := "go", ty := .unknown, action := true }],
    actions := [{ name := "press", params := [], body := [.command "go" []] }],
    view := .element "button" [] [("testId", .var "id")] [("press", "press", [])] [] :: more }
  let args (id : String) : List (String × Expr) := [("id", .str id), ("ms", trappingMs), ("go", .var "bump")]
  let cp : CProgram := {
    root := {
      name := "App",
      states := [
        { name := "trap", ty := .bool, init := .bool false },
        { name := "count", ty := .number, init := Expr.n 0 }],
      actions := [
        { name := "setTrap", params := [], body := [.assign "trap" (.bool true)] },
        { name := "bump", params := [], body := [.assign "count" (.binary .add (.var "count") (Expr.n 1))] }],
      view := [
        .use 0 "Frame" (args "frame-plain") [.element "text" [.str "fill"] [] [] []],
        .use 1 "Frame" (args "frame-delay") [.use 4 "Child" [("ms", Expr.n 25)] []],
        .use 2 "Wrap" (args "wrap") [],
        .use 3 "Btn" (args "btn") []] },
    components := [
      pressing "Frame" true [.children 0],
      pressing "Wrap" false [.use 0 "Child" [("ms", Expr.n 25)] []],
      pressing "Btn" false [],
      { name := "Child",
        props := [{ name := "ms", ty := .number }],
        states := [{ name := "n", ty := .number, init := Expr.n 0 }],
        actions := [{ name := "hit", params := [], body := [.assign "n" (.binary .add (.var "n") (Expr.n 1))] }],
        tasks := [{ name := "t", kind := .after, ms := .var "ms", action := "hit", gate := .some (.bool true) }] }] }
  let presses := match Expand.expand cp with
    | .ok p =>
      let (c0, o0) := boot p {}
      let (c1, o1) := runAction p {} c0 "setTrap" [] []
      let press (id : String) := dispatch p {} c1 id "press" .none
      let (cfPlain, ofPlain) := press "frame-plain"
      let (cfDelay, ofDelay) := press "frame-delay"
      let (cw, ow) := press "wrap"
      let (cb, ob) := press "btn"
      check p && ok o0 && ok o1 && ok ofPlain && ok ofDelay && ok ow && ok ob &&
        [cfPlain, cfDelay, cw, cb].all (numAt · "count" == 1)
    | .error _ => false
  presses

-- A child's delay reads only names the child declares (the compiler's `type-unknown-name`
-- in the child's scope): a parent's `ms` is not the child's. The app's locale and format
-- slots, which `contract lean` adds for `t(…)` and `formatNumber(…)`, may be read, directly
-- and through a derive, as the compiler accepts it; a program declaring neither refuses them.
-- The delay and the derives it reads are typed as written: `formatNumber(42, style)` with
-- `derive style = "decimal"` is refused (the compiler's `type-format-style`), directly and
-- through a derive, although inlining `style` would make its style a literal. A computed
-- digit count is a number, as the compiler types it.
#guard
  let undeclared : CProgram := {
    root := {
      name := "App",
      states := [{ name := "ms", ty := .number, init := Expr.n 25 }],
      view := [.use 0 "Child" [] []] },
    components := [{
      name := "Child",
      states := [{ name := "n", ty := .number, init := Expr.n 0 }],
      actions := [{ name := "hit", params := [], body := [.assign "n" (.binary .add (.var "n") (Expr.n 1))] }],
      tasks := [{ name := "t", kind := .after, ms := .var "ms", action := "hit", gate := .some (.bool true) }] }] }
  let undeclaredOk := match Expand.expand undeclared with
    | .error e => e == "task `t`'s delay reads `ms`, which `Child` does not declare"
    | .ok _ => false
  let ok (o : Outcome) := match o with | .ok => true | _ => false
  let fmtRecord := "\u001E.\u001E,\u001E331\u001E{#}\u001F-{#}"
  let tExpr : Expr := .call "length" [.call "t" [.var "#locale", .str "title"]]
  let fmtExpr : Expr := .call "length" [.call "formatNumber" [Expr.n 1000, .str "decimal", .str "", .var "#format"]]
  let mkLoc (expr : Expr) (viaDerive : Bool) (locale format : Option String) : CProgram := {
    root := { name := "App", view := [.use 0 "Child" [] []] },
    components := [{
      name := "Child",
      states := [{ name := "n", ty := .number, init := Expr.n 0 }],
      derives := if viaDerive then [{ name := "d", ty := .number, body := expr }] else [],
      actions := [{ name := "hit", params := [], body := [.assign "n" (.binary .add (.var "n") (Expr.n 1))] }],
      tasks := [{ name := "t", kind := .after, ms := if viaDerive then .var "d" else expr,
                  action := "hit", gate := .some (.bool true) }] }],
    strings := [("en", [("title", "Ready"), (Format.formatKey, fmtRecord)])],
    locale, format }
  let armsAt (ms : F64) (cp : CProgram) : Bool := match Expand.expand cp with
    | .ok p =>
      let (c0, o0) := boot p {}
      check p && ok o0 && c0.timers.any fun tm => tm.armed && tm.interval == ms && tm.next == ms
    | .error _ => false
  let armsAt5 := armsAt 5
  let refused (cp : CProgram) : Bool := match Expand.expand cp with | .error _ => true | .ok _ => false
  let fmtStyled : Expr := .call "length" [.call "formatNumber" [Expr.n 42, .var "style", .str "", .var "#format"]]
  let withStyle (cp : CProgram) : CProgram := { cp with components := cp.components.map fun c =>
    { c with derives := { name := "style", ty := .string, body := .str "decimal" } :: c.derives } }
  -- A prop as the digit count (`Child(digits=2)`): "42.00".
  let fmtDigits : Expr := .call "length" [.call "formatNumber" [Expr.n 42, .str "decimal", .var "digits", .str ""]]
  let withDigits (cp : CProgram) : CProgram := {
    cp with
    root.view := [.use 0 "Child" [("digits", Expr.n 2)] []],
    components := cp.components.map fun c => { c with props := [{ name := "digits", ty := .number }] } }
  -- `t("greeting", name=ms)` beside the child's `action toString`: `contract lean` writes the
  -- placeholder as a one-part template, "Hello, 25!"; an authored `toString(ms)` names the action.
  let greeting (placeholder : Expr) : CProgram := {
    root := { name := "App", view := [.use 0 "Child" [("ms", Expr.n 25)] []] },
    components := [{
      name := "Child",
      props := [{ name := "ms", ty := .number }],
      states := [{ name := "n", ty := .number, init := Expr.n 0 }],
      actions := [
        { name := "hit", params := [], body := [.assign "n" (.binary .add (.var "n") (Expr.n 1))] },
        { name := "toString", params := [], body := [.assign "n" (Expr.n 0)] }],
      tasks := [{ name := "t", kind := .after, action := "hit", gate := .some (.bool true),
                  ms := .call "length" [.call "t" [.var "#locale", .str "greeting", .str "name", placeholder]] }] }],
    strings := [("en", [("greeting", "Hello, {$name}!")])],
    locale := .some "#locale" }
  undeclaredOk &&
    [false, true].all (fun viaDerive =>
      armsAt5 (mkLoc tExpr viaDerive (.some "#locale") .none) &&
      armsAt5 (mkLoc fmtExpr viaDerive .none (.some "#format")) &&
      armsAt5 (withStyle (mkLoc fmtExpr viaDerive .none (.some "#format"))) &&
      armsAt5 (withDigits (mkLoc fmtDigits viaDerive .none .none)) &&
      refused (withStyle (mkLoc fmtStyled viaDerive .none (.some "#format")))) &&
    refused (mkLoc tExpr false .none .none) &&
    refused (mkLoc fmtExpr false .none .none) &&
    armsAt 10 (greeting (.template [.var "ms"])) &&
    refused (greeting (.call "toString" [.var "ms"]))

-- In an app with `routes`, a delay's call of an action prop named like a router function,
-- given a `Router`, is that function in the child's scope (`routes.rs` `value_call`). It
-- stays one in the root only when the prop is bound, uncurried, to a root action whose
-- name is also a router function's. The delay must be a number in the child's own scope.
-- `Child(router=nav, depth=depth)` and `depth=depth()` arm at `depth(nav)`, and
-- `replace=push` at `depth(push(nav, "/"))`, also on a `match` binder holding the
-- `Router`: 1 ms on the home route, as in the compiler's flat program. The compiler
-- refuses each other case, and so does Lean: renamed to an action that is not a router
-- function (`depth=goDeep`, `replace=other`) or so that the delay does not type
-- (`back=depth`, `go=depth`), curried (`depth=depth(nav)` with `depth()`), bound to no
-- root action, shadowed by `fn depth`, returning a `Router` (`back=back`), a mistyped prop
-- (`x: string` given `nav`), a non-action binding (`depth=10`), the child's own
-- `action depth`, `depth(1)`, and a binder that hides the `Router` prop.
#guard
  let ok (o : Outcome) := match o with | .ok => true | _ => false
  let field (name : String) (ty : Ty) : Field := { name, ty }
  let shapes : List Shape := [
    { name := "Entry", fields := [field "id" .number, field "name" .string, field "url" .string,
        field "tab" .string, field "params" (.record "Params"), field "fragment" .string] },
    { name := "Params", fields := [] },
    { name := "Router", fields := [field "tab" .string, field "tabs" (.list (.record "Tab")), field "next" .number] },
    { name := "Tab", fields := [field "name" .string, field "stack" (.list (.record "Entry"))] }]
  let mkApp (fns : List FnDecl) (rootActions : List ActionDecl) (useArgs : List (String × Expr))
      (c : CComponent) : CProgram := {
    shapes, fns,
    root := {
      name := "App",
      states := [{ name := "hits", ty := .number, init := Expr.n 0 }],
      actions := rootActions,
      view := [.use 0 "Child" useArgs []] },
    components := [c],
    routes := [{ name := "home", pattern := "/" }, { name := "notfound", pattern := "", notfound := true }],
    router := .some "nav" }
  let mkChild (props : List PropDecl) (ms : Expr) (own : List ActionDecl := []) : CComponent := {
    name := "Child", props,
    states := [{ name := "n", ty := .number, init := Expr.n 0 }],
    actions := own ++ [{ name := "hit", params := [], body := [.assign "n" (.binary .add (.var "n") (Expr.n 1))] }],
    tasks := [{ name := "t", kind := .after, ms, action := "hit", gate := .some (.bool true) }] }
  let act (name : String) (params : List (String × Ty) := []) : ActionDecl :=
    { name, params, body := [.assign "hits" (.binary .add (.var "hits") (Expr.n 1))] }
  let fnDepth : FnDecl := { name := "depth", params := [("n", .number)], ret := .number, body := .var "n" }
  let depthOfRouter : Expr := .call "depth" [.var "router"]
  let depthOfReplace : Expr := .call "depth" [.call "replace" [.var "router", .str "/"]]
  let ownDepth : ActionDecl := { name := "depth", params := [], body := [.assign "n" (Expr.n 2)] }
  let routerAnd (p : String) : List PropDecl :=
    [{ name := "router", ty := .record "Router" }, { name := p, ty := .unknown, action := true }]
  let refused (cp : CProgram) : Bool := match Expand.expand cp with
    | .error _ => true
    | .ok p => !check p
  let armsAt1 (cp : CProgram) : Bool := match Expand.expand cp with
    | .ok p =>
      let (c0, o0) := boot p {}
      check p && ok o0 && c0.timers.any fun tm => tm.armed && tm.interval == 1 && tm.next == 1
    | .error _ => false
  armsAt1 (mkApp [] [act "depth"] [("router", .var "nav"), ("depth", .var "depth")]
      (mkChild (routerAnd "depth") depthOfRouter)) &&
    armsAt1 (mkApp [] [act "depth"] [("router", .var "nav"), ("depth", .call "depth" [])]
      (mkChild (routerAnd "depth") depthOfRouter)) &&
    armsAt1 (mkApp [] [act "push"] [("router", .var "nav"), ("replace", .var "push")]
      (mkChild (routerAnd "replace") depthOfReplace)) &&
    refused (mkApp [] [act "other"] [("router", .var "nav"), ("replace", .var "other")]
      (mkChild (routerAnd "replace") depthOfReplace)) &&
    -- A `match` binder has its type: `some(r)` of an `option<Router>` is a `Router`, and a
    -- binder `router` of an `option<number>` hides the `Router` prop of that name.
    armsAt1 (mkApp [] [act "push"] [("maybe", .some (.var "nav")), ("replace", .var "push")]
      (mkChild [{ name := "maybe", ty := .option (.record "Router") }, { name := "replace", ty := .unknown, action := true }]
        (.matchOpt (.var "maybe") "r" (.call "depth" [.call "replace" [.var "r", .str "/"]]) (Expr.n 7)))) &&
    refused (mkApp [] [act "push"] [("router", .var "nav"), ("maybe", .some (Expr.n 5)), ("replace", .var "push")]
      (mkChild (routerAnd "replace" ++ [{ name := "maybe", ty := .option .number }])
        (.matchOpt (.var "maybe") "router" depthOfReplace (Expr.n 7)))) &&
    refused (mkApp [] [act "goDeep"] [("router", .var "nav"), ("depth", .var "goDeep")]
      (mkChild (routerAnd "depth") depthOfRouter)) &&
    refused (mkApp [] [] [("router", .var "nav"), ("depth", .var "depth")]
      (mkChild (routerAnd "depth") depthOfRouter)) &&
    refused (mkApp [] [act "depth"] [("router", .var "nav")]
      (mkChild [{ name := "router", ty := .record "Router" }] depthOfRouter [ownDepth])) &&
    refused (mkApp [] [act "depth"] [("router", .var "nav"), ("depth", .var "depth")]
      (mkChild (routerAnd "depth") (.call "depth" [Expr.n 1]))) &&
    -- Renamed router action props (`back=depth`, `go=depth`), including `depth(back(router))`.
    refused (mkApp [] [act "depth"] [("router", .var "nav"), ("back", .var "depth")]
      (mkChild (routerAnd "back") (.call "back" [.var "router"]))) &&
    refused (mkApp [] [act "depth"] [("router", .var "nav"), ("go", .var "depth")]
      (mkChild (routerAnd "go") (.call "go" [.var "router"]))) &&
    refused (mkApp [] [act "depth"] [("router", .var "nav"), ("back", .var "depth")]
      (mkChild (routerAnd "back") (.call "depth" [.call "back" [.var "router"]]))) &&
    refused (mkApp [] [act "back"] [("router", .var "nav"), ("back", .var "back")]
      (mkChild (routerAnd "back") (.call "back" [.var "router"]))) &&
    -- Curried action prop `depth=depth(nav)` with `after(depth(), hit)`.
    refused (mkApp [] [act "depth" [("r", .record "Router")]] [("depth", .call "depth" [.var "nav"])]
      (mkChild [{ name := "depth", ty := .unknown, action := true }] (.call "depth" []))) &&
    -- App `fn depth` shadows router `depth` and collides with `action prop depth`.
    refused (mkApp [fnDepth] [act "depth"] [("depth", .var "depth")]
      (mkChild [{ name := "depth", ty := .unknown, action := true }] (.call "depth" [Expr.n 5]))) &&
    -- Child-scope type mismatch (`x: string` passed `nav`) and non-action binding (`depth=10`).
    refused (mkApp [] [act "depth"] [("x", .var "nav"), ("depth", .var "depth")]
      (mkChild [{ name := "x", ty := .string }, { name := "depth", ty := .unknown, action := true }]
        (.call "depth" [.var "x"]))) &&
    refused (mkApp [] [act "depth"] [("router", .var "nav"), ("depth", Expr.n 10)]
      (mkChild (routerAnd "depth") depthOfRouter))

-- A status function is resolved ahead of any action of its name (`lib.rs` `infer`), in
-- the child's scope and again in the root's. With `Child(pending=pending)`, `pending(got)`
-- reads the child's unanswered mutation, directly or through a derive, so the task arms at
-- 100 ms, as in the compiler's flat program. Bound to a root action of another name
-- (`pending=other`), or as the child's own `action pending`, the call is an action's in
-- the root, and the compiler refuses it.
#guard
  let ok (o : Outcome) := match o with | .ok => true | _ => false
  let mkApp (rootAction : String) (bound viaDerive : Bool) : CProgram := {
    shapes := [{ name := "Ack", fields := [{ name := "n", ty := .number }] }],
    records := ["Ack"],
    root := {
      name := "App",
      states := [{ name := "hits", ty := .number, init := Expr.n 0 }],
      actions := [{ name := rootAction, params := [],
                    body := [.assign "hits" (.binary .add (.var "hits") (Expr.n 1))] }],
      view := [.use 0 "Child" (if bound then [("pending", .var rootAction)] else []) []] },
    components := [{
      name := "Child",
      props := if bound then [{ name := "pending", ty := .unknown, action := true }] else [],
      states := [{ name := "n", ty := .number, init := Expr.n 0 }],
      derives := if viaDerive then [{ name := "busy", ty := .bool, body := .call "pending" [.var "got"] }] else [],
      mutations := [{ name := "got", ty := .record "Ack" }],
      actions := (if bound then [] else [{ name := "pending", params := [], body := [] }]) ++
        [{ name := "hit", params := [], body := [.assign "n" (.binary .add (.var "n") (Expr.n 1))] }],
      tasks := [{ name := "t", kind := .after, action := "hit", gate := .some (.bool true),
                  ms := .ternary (if viaDerive then .var "busy" else .call "pending" [.var "got"])
                    (Expr.n 250) (Expr.n 100) }] }] }
  let armsAt100 (cp : CProgram) : Bool := match Expand.expand cp with
    | .ok p =>
      let (c0, o0) := boot p {}
      check p && ok o0 && c0.timers.any fun tm => tm.armed && tm.interval == 100 && tm.next == 100
    | .error _ => false
  let refused (cp : CProgram) : Bool := match Expand.expand cp with
    | .error e => e == "task `t`'s delay cannot use action `pending`"
    | .ok _ => false
  [false, true].all fun viaDerive =>
    armsAt100 (mkApp "pending" true viaDerive) && refused (mkApp "other" true viaDerive) &&
      refused (mkApp "other" false viaDerive)

-- Capture propagation carries a callee's captures up a chain of same-component calls
-- (`a` → `b` → `c`), and an action that calls and reads nothing takes none.
#guard
  let trappingMs : Expr :=
    .call "length" [.call "range" [.ternary (.var "trap") (Expr.n (-1)) (Expr.n 25)]]
  let ok (o : Outcome) := match o with | .ok => true | _ => false
  let numAt (c : Config) (x : String) : F64 := match lookup x c.slots with | .some (.num f) => f | _ => F64.nan
  let cp : CProgram := {
    root := {
      name := "App",
      states := [
        { name := "trap", ty := .bool, init := .bool false },
        { name := "count", ty := .number, init := Expr.n 0 }],
      actions := [
        { name := "setTrap", params := [], body := [.assign "trap" (.bool true)] },
        { name := "add", params := [("n", .number)],
          body := [.assign "count" (.binary .add (.var "count") (.var "n"))] }],
      view := [.use 0 "Chain" [("ms", trappingMs), ("step", Expr.n 7), ("onDone", .var "add")] []] },
    components := [{
      name := "Chain",
      props := [
        { name := "ms", ty := .number },
        { name := "step", ty := .number },
        { name := "onDone", ty := .unknown, action := true }],
      actions := [
        { name := "c", params := [], body := [.command "onDone" [.var "step"]] },
        { name := "b", params := [], body := [.command "c" []] },
        { name := "a", params := [], body := [.command "b" []] },
        { name := "idle", params := [], body := [] }],
      tasks := [{ name := "t", kind := .after, ms := .var "ms", action := "a", gate := .some (.bool true) }] }] }
  match Expand.expand cp with
  | .ok p =>
    let (c0, o0) := boot p {}
    let (c1, o1) := runAction p {} c0 "setTrap" [] []
    let (c2, o2) := advance p {} c1 25
    let idleCaps := (p.actions.find? (·.name == "idle#1")).map (·.params.length)
    let aCaps := (p.actions.find? (·.name == "a#1")).map (·.params.length)
    check p && ok o0 && ok o1 && ok o2 && idleCaps == .some 0 && aCaps == .some 1 && numAt c2 "count" == 7
  | .error _ => false

/-- An authored `after(-1, …)` is not well typed, even under a closed `when`
(`lower-timer-interval`), so no well-typed program arms a timer at a negative deadline. -/
theorem negative_literal_not_wellTyped :
    ¬ WellTyped (delayProg (afterTask (.unary .neg (.num 0x3ff0000000000000)) (gate := .some (.bool false)))) := by
  intro h
  obtain ⟨ms, hlit, hvalid⟩ := h.taskLiterals _ (List.mem_singleton.mpr rfl) (by decide)
  simp only [afterTask, Expr.numLiteral?, Option.some.injEq] at hlit
  subst hlit
  exact absurd (hvalid (.inl rfl)) (by native_decide)

-- `type-prop-hides-fn`: a child action prop or inject sharing a name with an app `fn`
-- is rejected when a derive calls that name free (even with no timers and even when bound
-- to a same-named parent action), while expression binders and handler-only uses pass.
#guard
  let fnTwice : FnDecl := {
    name := "twice", params := [("n", .number)], ret := .number,
    body := .binary .mul (.var "n") (Expr.n 2) }
  let mkProp (parentAct : String) (deriveBody : Expr) : CProgram := {
    fns := [fnTwice],
    root := {
      name := "App",
      states := [{ name := "got", ty := .number, init := Expr.n 0 }],
      actions := [{ name := parentAct, params := [("n", .number)],
                    body := [.assign "got" (.var "n")] }],
      view := [.use 0 "Child" [("twice", .var parentAct)] []] },
    components := [{
      name := "Child",
      props := [{ name := "twice", ty := .unknown, action := true }],
      derives := [{ name := "d", ty := .number, body := deriveBody }],
      view := [.element "text" [.template [.var "d"]] [] [] []] }] }
  let mkInject : CProgram := {
    fns := [fnTwice],
    root := {
      name := "App",
      actions := [{ name := "record", params := [("n", .number)], body := [] }],
      provides := [{ name := "twice", expr := .var "record" }],
      view := [.use 0 "Child" [] []] },
    components := [{
      name := "Child",
      injects := [{ name := "twice", ty := .unknown, action := true }],
      derives := [{ name := "d", ty := .number, body := .call "twice" [Expr.n 5] }],
      view := [.element "text" [.template [.var "d"]] [] [] []] }] }
  let handlerOnly : CProgram := {
    fns := [fnTwice],
    root := {
      name := "App",
      states := [{ name := "got", ty := .number, init := Expr.n 0 }],
      actions := [{ name := "record", params := [("n", .number)],
                    body := [.assign "got" (.var "n")] }],
      view := [.use 0 "Child" [("twice", .var "record")] []] },
    components := [{
      name := "Child",
      props := [{ name := "twice", ty := .unknown, action := true }],
      view := [.element "button" [] [("testId", .str "go")] [("press", "twice", [Expr.n 5])] []] }] }
  let rejected (cp : CProgram) : Bool := match Expand.expand cp with
    | .error _ => true
    | .ok p => !check p
  let numAt (c : Config) (x : String) : F64 := match lookup x c.slots with | .some (.num f) => f | _ => F64.nan
  let ok (o : Outcome) := match o with | .ok => true | _ => false
  let boundDerive := mkProp "record" (.matchOpt (.some (Expr.n 7)) "twice" (.call "twice" [Expr.n 1]) (Expr.n 0))
  let boundOk := match Expand.expand boundDerive with
    | .ok p =>
      let (c0, o0) := boot p {}
      check p && ok o0 && match c0.view with
        | [v] => v.tag == "text" && v.text == .some "2"
        | _ => false
    | .error _ => false
  let handlerOk := match Expand.expand handlerOnly with
    | .ok p =>
      let (c0, o0) := boot p {}
      let (c1, o1) := dispatch p {} c0 "go" "press" .none
      check p && ok o0 && ok o1 && numAt c1 "got" == 5
    | .error _ => false
  rejected (mkProp "record" (.call "twice" [Expr.n 5])) &&
    rejected (mkProp "twice" (.call "twice" [Expr.n 5])) &&
    rejected mkInject && boundOk && handlerOk

-- Action-valued child derives keep curried action-prop and child-action substitution:
-- (1) root and child both declare `activate`, child derives `chosen = activate(7)` and
--     passes it to `Button(tap=chosen)` — pressing updates the child's counter, not the root's;
-- (2) `Middle` forwards an action prop `derive forward = run(1)` to `Leaf(go=forward)`;
-- (3) `Middle` forwards its own action `derive forward = add(1)` to `Leaf(go=forward)`.
#guard
  let numAt (c : Config) (x : String) : F64 := match lookup x c.slots with | .some (.num f) => f | _ => F64.nan
  let ok (o : Outcome) := match o with | .ok => true | _ => false
  let leaf : CComponent := {
    name := "Leaf",
    props := [{ name := "go", ty := .unknown, action := true }],
    view := [.element "button" [] [("testId", .str "go")] [("press", "go", [])] []] }
  let sameNameActivate : CProgram := {
    root := {
      name := "App",
      states := [{ name := "rootCount", ty := .number, init := Expr.n 0 }],
      actions := [{ name := "activate", params := [("v", .number)],
                    body := [.assign "rootCount" (.var "v")] }],
      view := [.use 0 "Panel" [] []] },
    components := [
      { name := "Panel",
        states := [{ name := "childCount", ty := .number, init := Expr.n 0 }],
        derives := [{ name := "chosen", ty := .unknown, body := .call "activate" [Expr.n 7] }],
        actions := [{ name := "activate", params := [("v", .number)],
                      body := [.assign "childCount" (.var "v")] }],
        view := [.use 1 "Leaf" [("go", .var "chosen")] []] },
      leaf] }
  let forwardProp : CProgram := {
    root := {
      name := "App",
      states := [{ name := "total", ty := .number, init := Expr.n 0 }],
      actions := [{ name := "add", params := [("a", .number)],
                    body := [.assign "total" (.binary .add (.var "total") (.var "a"))] }],
      view := [.use 0 "Middle" [("run", .var "add")] []] },
    components := [
      { name := "Middle",
        props := [{ name := "run", ty := .unknown, action := true }],
        derives := [{ name := "forward", ty := .unknown, body := .call "run" [Expr.n 1] }],
        view := [.use 1 "Leaf" [("go", .var "forward")] []] },
      leaf] }
  let forwardOwn : CProgram := {
    root := { name := "App", view := [.use 0 "Middle" [] []] },
    components := [
      { name := "Middle",
        states := [{ name := "total", ty := .number, init := Expr.n 0 }],
        derives := [{ name := "forward", ty := .unknown, body := .call "add" [Expr.n 1] }],
        actions := [{ name := "add", params := [("a", .number)],
                      body := [.assign "total" (.binary .add (.var "total") (.var "a"))] }],
        view := [.use 1 "Leaf" [("go", .var "forward")] []] },
      leaf] }
  let activateOk := match Expand.expand sameNameActivate with
    | .ok p =>
      let (c0, o0) := boot p {}
      let (c1, o1) := dispatch p {} c0 "go" "press" .none
      check p && ok o0 && ok o1 && numAt c1 "rootCount" == 0 && numAt c1 "childCount#1" == 7
    | .error _ => false
  let propOk := match Expand.expand forwardProp with
    | .ok p =>
      let (c0, o0) := boot p {}
      let (c1, o1) := dispatch p {} c0 "go" "press" .none
      let hOk := match p.view with
        | [.element "button" _ _ [("press", "add", [a])] _] => reprStr a == reprStr (Expr.n 1)
        | _ => false
      check p && hOk && ok o0 && ok o1 && numAt c1 "total" == 1
    | .error _ => false
  let ownOk := match Expand.expand forwardOwn with
    | .ok p =>
      let (c0, o0) := boot p {}
      let (c1, o1) := dispatch p {} c0 "go" "press" .none
      let hOk := match p.view with
        | [.element "button" _ _ [("press", "add#1", [a])] _] => reprStr a == reprStr (Expr.n 1)
        | _ => false
      check p && hOk && ok o0 && ok o1 && numAt c1 "total#1" == 1
    | .error _ => false
  activateOk && propOk && ownOk

-- Owned task gates and keys are checked for clock reads in their arm's clock
-- environment, and per-field record clock dependencies flow through `fn` returns.
#guard
  let rowShape : Shape := { name := "Row", fields := [{ name := "ms", ty := .number }, { name := "stamp", ty := .number }] }
  let makeFn : FnDecl := {
    name := "make", params := [], ret := .record "Row",
    body := .record "Row" .none [("ms", Expr.n 250), ("stamp", .call "performanceNow" [])] }
  let ownedProgram (subject : Expr) (gate : Option Expr) (key : Option Expr) : Program := {
    shapes := [rowShape],
    fns := [makeFn],
    states := [{ name := "c#1", ty := .number, init := Expr.n 0, owner := .some (1, 0) }],
    actions := [{ name := "hit#1", params := [], body := [.assign "c#1" (.binary .add (.var "c#1") (Expr.n 1))] }],
    tasks := [{ name := "t#1", kind := .after, ms := Expr.n 100, action := "hit#1",
                gate, key, owner := .some (1, 0) }],
    view := [.element "column" [] [] [] [
      .matchN 1 subject "r"
        [.element "text" [.var "c#1"] [] [] []]
        [.element "text" [.str "no"] [] [] []] ]] }
  -- Direct clock binding in owned task key or gate is refused even with a literal delay.
  let directKeyRefused := !check (ownedProgram (.some (.call "performanceNow" [])) (.some (.bool true)) (.some (.var "r")))
  let directGateRefused := !check (ownedProgram (.some (.call "performanceNow" [])) (.some (.binary .gt (.var "r") (Expr.n 0))) .none)
  -- Through `fn make()`, `r.ms` is clean while `r.stamp` is clock-dependent.
  let fnCleanFieldOk := check (ownedProgram (.some (.call "make" [])) (.some (.bool true)) (.some (.member (.var "r") "ms")))
  let fnClockFieldRefused := !check (ownedProgram (.some (.call "make" [])) (.some (.bool true)) (.some (.member (.var "r") "stamp")))
  directKeyRefused && directGateRefused && fnCleanFieldOk && fnClockFieldRefused

end ComputedDelay
