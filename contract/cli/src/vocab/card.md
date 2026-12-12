<!--
`contract vocab` with no name prints the card (LLP 1116.010 D1): what a builder looks up one call at a
time, in one read, at most 12 KB (`contract/cli/tests/it/vocab.rs` holds it). `docs/card.md` is the same
text checked in for builders that read files (LLP 1116.011 D1; a test keeps the two identical). `card.rs` generates it from
the tables: the functions from the roster and the grammar, the parts from `exact:content`'s calls, the
steps from docs/recipes/tests.md, the agent's operations from scripts/help.mjs, the symbols from the
schema. This file holds what no table says, and a test checks it against them: every tag, attribute and
event named below exists, every function it rewrites exists, every `contract` block compiles.

A section is `## name`. `functions`: `name: text` replaces that function's generated line, `name: (text)`
adds words to it. `tags`: `tag tag | attribute attribute | event event`, checked word by word. `how`: a
`### title`, its rule, one fence: `contract` lines of an app without its frame (a test puts the file-level lines,
the component's and the view's in place and compiles it) or `contract-test` (parsed); the `--flags` a rule names
are checked against scripts/help.mjs.
-->

## intro
Look up: `contract vocab <name> …`; list: `--all`.

## functions
at: xs.at(i) -> option<T>  (-1 is last)
calendarDiff: calendarDiff(from, to, "years"|"months") -> option<number>  (whole; YYYY-MM-DD)
concat: xs.concat(ys) -> T[]
filter: xs.filter(x => bool) -> T[]
flat: xs.flat() -> T[]
first: first(xs) -> option<T>
foldAccents: (strip accents)
formatShortcut: formatShortcut(chord) -> string  (⇧⌘O or Ctrl+Shift+O; empty on server)
formatDate: formatDate(msOrDayKey, offset, "medium"|"month-year"|"month-day"|"weekday"|"weekday-short"|"weekday-narrow"|"month"|"month-short"|"iso") -> string
formatDay: formatDay(then, now, offset, "day"|"day-time"|"list"|"section") -> string  (Today)
formatDecimal: (cents to "12.34"; literal digits)
formatNumber: formatNumber(n, "currency", code) | formatNumber(n, "decimal", digits?) | formatNumber(n, "compact"|"percent") -> string
formatTime: formatTime(ms, offset, "short"|"2-digit"|"iso") -> string  (2:13 PM; offset: min east of UTC)
frame: (action)
includes: s.includes(x) -> bool  (text or list)
indexOf: s.indexOf(x) -> number  (-1 for none)
isEmpty: s.isEmpty() -> bool
join: xs.join(sep) -> string
length: s.length -> number  (text or list)
map: xs.map(x => U) -> U[]
measure: (action)
parseNumber: (none for "12px")
performanceNow: (ms since launch)
rangeFrame: (action)
round: (half up)
scrollMetrics: (action)
slice: s.slice(start, end?) -> text|list
sortBy: sortBy(xs, x => key, "desc"?) -> T[]  (stable)
t: t("key", name=value) -> string  (localized)
toString: x.toString() -> string

## tags
view box row column main nav article aside section header footer hr table caption thead tbody tfoot tr th td dl dt dd | id testId role title tabindex aria-live | press hover key keyup focus blur contextmenu dblclick
text | markup | selectionchange
image | alt decoding | load
button | disabled buttonStyle destructive | press
link | href | press
input textarea | value placeholder maxlength inputmode enterkeyhint autocomplete autocapitalize autocorrect spellcheck writingsuggestions autofocus disabled readonly emojiPicker | input change select selectionchange beforeinput compositionstart compositionend
input | type min max step checked name accept multiple keyboardDoneButton | submit
textarea | rows markup
select | value disabled | change
option | value
time | datetime format
progress | value max start end
list | listStyle appearance virtualized refreshing scroll-start | reachstart reachend visiblerangechange refresh
scroll | scrollTop scrollZoom navigationScroll keyboardDismissMode | scroll scrollend
dialog | closedby | cancel close

## rules
- After captured args, fields/selects/dates pass text; checkboxes/switches bools; ranges numbers; `press`/`submit` none. `change=set(i.id)` calls `set(id, payload)`.

```contract
component App
  state low = ""
  state on = false
  action setLow(v: string)
    low = v
  action setOn(b: bool)
    on = b
  view
    column
      input value=low input=setLow inputmode="decimal" min=-40 aria-label="Low"
      input type="checkbox" checked=on change=setOn aria-label="On"
```
- `select value=v change=set` holds `option "Label" value="x"`. Tabs: a `row role="tablist"` of `button role="tab" aria-controls="panel-x" aria-selected=… press=…`, each panel a `column role="tabpanel" id="panel-x"`; `routes nav`, `tab`, `select(nav, name)`.
- `min`, `max`, `step` are numbers; with `inputmode="decimal"` a negative `min` gives the pad a ± key.
- Screen readers announce mounted `text role="status"` or `"alert"` changes (`vocab live`).
- Not in Contract: abs pow sort reduce find some every contains padStart parseInt.

## how
### a second screen, a sheet
Use a route per screen. Sheets set `navigationPresentation="modal"`; Cancel uses `navigationBack` id (`pattern list-detail`).
```contract
routes nav
  home "/"
    edit "/edit"
action open
  nav = push(nav, "/edit")
action back
  nav = back(nav)
action save
  nav = back(nav)
main navigationKey=`${top(nav).id}` navigationBack="back"
  for e in stack(nav) key=e.id
    if e.name == "home"
      column navigationKey=`${e.id}` position="absolute" inset=0
        header
          text "Notes" role="heading" aria-level=1
          button press=open
            text "New"
    if e.name == "edit"
      column navigationKey=`${e.id}` navigationPresentation="modal" position="absolute" inset=0
        header
          button id="back" press=back aria-label="Cancel"
            image "symbol:close"
          text "New" role="heading"
          button press=save buttonStyle="bordered-prominent" aria-label="Save"
            image "symbol:checkmark"
```
### a confirmation
Confirm destructive actions: `aria-label` asks, `press` acts, `command="close"` closes (Cancel omits `press`); or `showModal(id)`.
```contract
state n = 1
action remove
  n = 0
button commandfor="remove" command="show-modal"
  text "Remove"
dialog id="remove" role="alertdialog" aria-label="Delete it?"
  button press=remove destructive=true commandfor="remove" command="close"
    text "Delete"
  button commandfor="remove" command="close"
    text "Cancel"
```
### a timer
`every(ms, action)` repeats; `after(ms, action)` runs once. Options: `wait=frame|update|scrollend|idle`, `max=ms`, `tolerance=ms`.
```contract
state now = 0
task tick mount
  every(1000, step)
action step
  now = performanceNow()
text `${now}`
```
### keeping a value
`persist`: root `state` (number/string/bool, option or list), ≤16 KB. Records go in a source (`files-and-grants`).
```contract
state units = "C" persist
```
### colour
Leave accent unsaid (brand: app.forma) and controls unpainted; elsewhere use a role (follows scheme): text `label`/`secondary-label`, card `secondary-background`, fill `secondary-fill`, hue `system-red`… No hex.
```contract
main
  text "Total" color="-exact-secondary-label"
  view padding=12 background-color="-exact-secondary-background"
    text "Over" color="-exact-system-red"
```
### reading and writing data
app.ts's `loadItems`, `addItem` match their shape; refusals reply (`ok: false`), never throw. `then act` after `refreshes` runs on ok; `pending(added)` guards resends, `parallel` runs both.
```contract
shape Reply
  ok: bool
resource items = loadItems() as shape string[] else empty()
mutation added as shape Reply refreshes items
action add
  send added = addItem("Milk")
text items.join(", ")
```
### a dated record
Writes read the clock, not ticked `now`; `performanceNow()` restarts at 0. `"iso"` keys days as text; `formatDay(at, now, …)` labels them. Tests pin `epoch` and `time-zone`.
```contract
shape Time
  epochAtZero: number
  utcOffset: number
state days = []
resource time = exactTime() as shape Time
action log
  let at = time.epochAtZero + performanceNow()
  days = days.concat([formatDate(at, time.utcOffset, "iso")])
```
### a test, and verify
Fresh store per test; `reload` keeps it. `clock data` lands replies, `clock settle` ends motion. `bun exact.mjs verify` checks ends and relaunches (`verify ios` last; keep receipt and `--shots <dir>`).
```contract-test
test "a pick survives a relaunch"
  tap "pick"
  clock data
  reload
  expect text "n" == "1"
```
### composing a screen
One focal point; use parts, filled buttons, header search (`grouped-form`), buttons in `EmptyState`.
```contract
use SummaryCard from "exact:content"
column gap=16 padding=16
  SummaryCard(label="Streak", value="12", detail="days in a row", progress=none, symbol=none)
  button buttonStyle="filled"
    text "Log today"
```
