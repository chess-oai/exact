/-
The abstract syntax of an unexpanded Contract file: every component as
written, with its props, injects, `provide` section, `slot`, states,
derives and actions, and a view whose `Use` nodes are still uses.

`contract lean --components <file>` (contract/cli/src/lean.rs) emits one
of these for any program the compiler accepts. Its meaning is given
directly, instance by instance, in `Contract.CompSem`; `Contract.Expand`
is an expander mirroring `contract_syntax::inline`, and
`Contract.ExpandProof` relates the two.

Expressions and statements are `Contract.Expr` and `Contract.Stmt`: the
same language, read in a component's own scope. A handler names an action
of its component or an `action` prop; a tail call (LLP 1017 §11) is a
`command` naming an `action` prop.
-/
import Contract.Syntax

namespace Contract.Components

open Contract

/-- A prop or an inject: its declared type (`.unknown` where none resolves),
whether a type was written at all, and whether it is an `action` prop (an
action reference, never a value). -/
structure PropDecl where
  name : String
  ty : Ty := .unknown
  declared : Bool := true
  action : Bool := false
  deriving Repr, Inhabited

/-- A view node of a component as written. `id` names the node within its
component (preorder, from the emitter): an instance's identity is the path
of uses, region arms and `children` nodes that leads to it. -/
inductive CNode where
  | element (tag : String) (positional : List Expr) (props : List (String × Expr))
      (handlers : List (String × String × List Expr)) (children : List CNode)
  | when (id : Nat) (c : Expr) (thn els : List CNode)
  | each (id : Nat) (x : String) (index : Option String) (list key : Expr) (body : List CNode)
  | matchN (id : Nat) (subject : Expr) (x : String) (some none : List CNode)
  /-- `Name(arg=…, …)` with the nodes indented under it (its fill). -/
  | use (id : Nat) (name : String) (args : List (String × Expr)) (fill : List CNode)
  /-- Where a `slot` component's fill goes. -/
  | children (id : Nat)
  deriving Repr, Inhabited

/-- A token range in one source file (`contract_syntax::Span`). -/
structure Span where
  sourceId : Nat := 0
  line : Nat := 0
  col : Nat := 0
  endCol : Nat := 0
  deriving Repr, Inhabited, BEq, DecidableEq

/-- A `provide` or `slot` binding: its name, value expression, and authored
source span (`use_node.rs` compares spans to distinguish a nested use of
the same component's `slot` line from another supplier, LLP 1006 §2). -/
structure Provider where
  name : String
  expr : Expr
  span : Option Span := .none
  deriving Repr, Inhabited

/-- Identity of a `provide` or `slot` line: its emitted source span when
present, or `(component, isSlot, index)` for a hand-built `CComponent`. -/
inductive ProvideSite where
  | span (s : Span)
  | decl (component : String) (isSlot : Bool) (index : Nat)
  deriving Repr, Inhabited, BEq, DecidableEq

def Provider.site (component : String) (isSlot : Bool) (index : Nat) (p : Provider) : ProvideSite :=
  match p.span with
  | .some s => .span s
  | .none => .decl component isSlot index

/-- A component. Each instance owns its tasks. A child's resource is a
device fact, which the root holds once for the component, or a request
each instance owns (LLP 1035.005.004 D1); each instance sends a child's
mutations on its own (D6). -/
structure CComponent where
  name : String
  props : List PropDecl := []
  injects : List PropDecl := []
  /-- The `provide` section: each fills the same-named inject of every
  component used in this one's view, unless a nearer one provides it. -/
  provides : List Provider := []
  slot : Bool := false
  /-- The `slot` section's exposed names (LLP 1006 §2): each fills the
  same-named inject of every component used in this component's fill, and
  never overrides a name an enclosing `provide` or another component's
  `slot` supplies. -/
  exposes : List Provider := []
  states : List StateDecl := []
  derives : List DeriveDecl := []
  resources : List ResourceDecl := []
  mutations : List MutationDecl := []
  actions : List ActionDecl := []
  tasks : List TaskDecl := []
  view : List CNode := []
  deriving Repr, Inhabited

/-- The device facts a child may declare (`inline.rs` `reads_device`). -/
def CComponent.deviceResources (c : CComponent) : List ResourceDecl :=
  c.resources.filter fun r =>
    (r.source == "exactViewport" || r.source == "exactPage") && r.args.isEmpty && r.each.isNone

/-- The base resource name of a synthetic placeholder row `x#else`. -/
def placeholderBase? (name : String) : Option String :=
  if name.endsWith "#else" then
    .some (toString (name.dropSuffix "#else"))
  else
    .none

/-- A child's requests: every resource but its device facts and synthetic
placeholder rows (`x#else`). -/
def CComponent.ownedResources (c : CComponent) : List ResourceDecl :=
  c.resources.filter fun r =>
    !r.name.endsWith "#else" && !c.deviceResources.any (·.name == r.name)

/-- Synthetic source-backed placeholder rows (`x#else`) emitted for a child's
requests (`lean.rs` `resources_list`). -/
def CComponent.placeholderResources (c : CComponent) : List ResourceDecl :=
  c.resources.filter fun r =>
    match placeholderBase? r.name with
    | .some base => c.ownedResources.any (·.name == base)
    | .none => false

/-- One root resource for a child declaration, shared by all its instances. -/
def hoisted (component name : String) : String := s!"{name}@{component}"

def CComponent.resourceName (c : CComponent) (name : String) : String :=
  if c.deviceResources.any (·.name == name) then hoisted c.name name else name

/-- A whole file, unexpanded. The router's slot is not among the root's
states: it is the compiler's (the expander puts it first). -/
structure CProgram where
  shapes : List Shape := []
  fns : List FnDecl := []
  /-- The declared shapes that are not also `fn`s: a call naming one builds
  a record ahead of any name in scope (LLP 1035.005.000 D3). -/
  records : List String := []
  root : CComponent
  /-- Every other component, in file order. -/
  components : List CComponent := []
  routes : List RouteDecl := []
  router : Option String := .none
  /-- The strings tables and the resolved locale's slot (`Program.strings`,
  `Program.locale`). -/
  strings : List (String × List (String × String)) := []
  locale : Option String := .none
  /-- The format locale's slot, when a formatter reads a table's format data
  (LLP 1054.000.003 D6; the tables carry the data under `Format.formatKey`). -/
  format : Option String := .none
  /-- Sends declared by imported native modules that answer nothing
  (`Program.moduleEffects`). -/
  moduleEffects : List String := []
  deriving Repr, Inhabited

/-- Root resources followed by every child's device facts in declaration
order, including unused components, then `owned`, the requests each use
lifted (`inline.rs` `expand`). The emitter's synthetic placeholder rows
come after all authored resources. -/
def CProgram.resources (p : CProgram) (owned : List ResourceDecl := []) : List ResourceDecl :=
  let (root, placeholders) := p.root.resources.partition fun r => !r.name.endsWith "#else"
  let children := p.components.flatMap fun c =>
    c.deviceResources.map fun r => { r with name := hoisted c.name r.name }
  let childPlaceholders := p.components.flatMap fun c =>
    c.resources.filterMap fun r =>
      match placeholderBase? r.name with
      | .some base =>
        if c.deviceResources.any (·.name == base) then
          .some { r with name := s!"{hoisted c.name base}#else" }
        else .none
      | .none => .none
  let (owned, ownedPlaceholders) := owned.partition fun r => !r.name.endsWith "#else"
  root ++ children ++ owned ++ placeholders ++ childPlaceholders ++ ownedPlaceholders

/-- The resolved locale's slot, as `contract lean` writes it: a root state
of the base locale (the first table's), after the router's. -/
def CProgram.localeStates (p : CProgram) : List StateDecl :=
  let base := Expr.str ((p.strings.head?.map (·.1)).getD "")
  (match p.locale with
    | .some x => [{ name := x, ty := .string, init := base }]
    | .none => []) ++
  (match p.format with
    | .some x => [{ name := x, ty := .string, init := base }]
    | .none => [])

def CProgram.component? (p : CProgram) (name : String) : Option CComponent :=
  p.components.find? (·.name == name)

/-- The commands the host performs (`contract_syntax::HOST_COMMANDS`): a
statement naming one is never a call. -/
def hostCommands : List String :=
  ["blur", "copyText", "deliveryActivate", "deliveryCheck", "focus", "format", "haptic", "openURL",
   "reload", "selectText", "setSelectionRange", "setScheme", "showPicker", "share", "saveFile",
   "showOpenFilePicker", "showDirectoryPicker", "showSaveFilePicker", "requestPermission", "scrollIntoView", "postMessage", "preventDefault", "stopPropagation",
   "close", "playSound", "playSounds", "stopSounds", "setSounds", "requestMIDIAccess", "sendMIDI"]

/-- `c`'s statements with every same-component call made a `call` (calls.rs
`expand_file`, the bodies apart). -/
def ownCalls (c : CComponent) : List Stmt → List Stmt
  | [] => []
  | .command n args :: rest =>
    (if !hostCommands.contains n && c.actions.any (·.name == n) then .call n args else .command n args) ::
      ownCalls c rest
  | .ifS cnd a b :: rest => .ifS cnd (ownCalls c a) (ownCalls c b) :: ownCalls c rest
  | .matchS subj x a b :: rest => .matchS subj x (ownCalls c a) (ownCalls c b) :: ownCalls c rest
  | st :: rest => st :: ownCalls c rest

def ownCallsComponent (c : CComponent) : CComponent :=
  { c with actions := c.actions.map fun a => { a with body := ownCalls c a.body } }

/-- Every component's own calls made (calls.rs `expand_file`). -/
def ownCallsProgram (p : CProgram) : CProgram :=
  { p with root := ownCallsComponent p.root, components := p.components.map ownCallsComponent }

/-- Whether a statement of `body` is `name(…)`. -/
def commandsIn (name : String) : List Stmt → Bool
  | [] => false
  | .command n _ :: rest => n == name || commandsIn name rest
  | .ifS _ a b :: rest | .matchS _ _ a b :: rest => commandsIn name a || commandsIn name b || commandsIn name rest
  | _ :: rest => commandsIn name rest

end Contract.Components
