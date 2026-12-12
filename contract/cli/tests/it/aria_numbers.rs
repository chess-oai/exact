//! Written ARIA positions and counts on every role that takes one, and the
//! ARIA names ruled out for good (#2779, LLP 1166.001 D3).

use crate::source::{boxed, NoData, Source};
use exact_kernel::{Kernel, PropId};
use exact_runner::Runner;

fn boot(src: &str) -> Runner<Source> {
    Runner::boot(
        contract::compile(src).unwrap_or_else(|e| panic!("{e}")),
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

fn int(r: &Runner<Source>, test_id: &str, prop: PropId) -> Option<i64> {
    let key = r.kernel().find_by_test_id(test_id)[0];
    let id = r.kernel().node_by_key(key).unwrap().id;
    r.kernel().node(id).unwrap().props.get(prop)?.as_int()
}

fn pair(r: &Runner<Source>, test_id: &str) -> [Option<i64>; 2] {
    [PropId::AccessibilityPosInSet, PropId::AccessibilitySetSize].map(|p| int(r, test_id, p))
}

fn terminal_errors(app: &str, source: &str) -> String {
    let app = crate::diagnostics::App::new(app);
    let entry = app.write("app.contract", source);
    let advised = contract::compile_path_advised(
        &entry,
        false,
        contract_lower::Profile::Terminal,
        contract_lower::MAX_WARNINGS,
    );
    let errors = advised.compiled.0.err().expect("terminal refuses it");
    errors
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn a_set_position_is_written_on_every_set_item_role_and_tag() {
    let r = boot(
        r#"component App
  state wrap = true
  view
    column
      column role="feed"
        text "Post" role="article" aria-posinset=1 aria-setsize=20 testId="article"
        text "Reply" role="comment" aria-posinset=2 aria-setsize=20 testId="comment"
        text "Fallback" role="widget comment" aria-posinset=3 aria-setsize=20 testId="fallback"
      column role="list"
        text "Row" role="listitem" aria-posinset=1 aria-setsize=5 testId="listitem"
      column role="menu"
        button "Open" role="menuitem" aria-posinset=1 aria-setsize=3 testId="menuitem"
        button "Wrap" role="menuitemcheckbox" aria-posinset=2 aria-setsize=3 testId="menuitemcheckbox"
        button "Left" role="menuitemradio" aria-posinset=3 aria-setsize=3 testId="menuitemradio"
      column role="menu"
        button "Cut" aria-posinset=1 aria-setsize=2 testId="menu-button"
        link href="/paste" role="menuitem" aria-posinset=2 aria-setsize=2 testId="menu-link"
          text "Paste"
        column popover=none
          button "Clear" aria-posinset=1 aria-setsize=2 testId="menu-no-popover"
        column role=(wrap ? "group" : "presentation")
          button "Copy" aria-posinset=2 aria-setsize=2 testId="menu-wrapped"
      column role="listbox"
        text "Apple" role="option" aria-posinset=4 aria-setsize=10 testId="option"
      row role="radiogroup"
        button "A" role="radio" aria-posinset=1 aria-setsize=2 testId="radio"
      column role="treegrid"
        row role="row" aria-posinset=7 aria-setsize=50 testId="row"
      row role="tablist"
        button "Slide 2" role="tab" aria-posinset=2 aria-setsize=6 testId="tab"
      column role="tree"
        text "Node" role="treeitem" aria-posinset=2 aria-setsize=-1 testId="treeitem"
      ul
        li aria-posinset=5 aria-setsize=12 testId="li"
          text "Item"
      article aria-posinset=2 aria-setsize=8 testId="tag-article"
        text "Story"
      table
        tr aria-posinset=3 aria-setsize=9 testId="tr"
          td
            text "Cell"
      input type="radio" aria-posinset=2 aria-setsize=3 testId="input-radio"
      select
        option value="a" aria-posinset=1 aria-setsize=5 testId="tag-option"
          text "A"
"#,
    );
    for (id, position, size) in [
        ("article", 1, 20),
        ("comment", 2, 20),
        ("fallback", 3, 20),
        ("listitem", 1, 5),
        ("menuitem", 1, 3),
        ("menuitemcheckbox", 2, 3),
        ("menuitemradio", 3, 3),
        ("menu-button", 1, 2),
        ("menu-link", 2, 2),
        ("menu-no-popover", 1, 2),
        ("menu-wrapped", 2, 2),
        ("option", 4, 10),
        ("radio", 1, 2),
        ("row", 7, 50),
        ("tab", 2, 6),
        ("treeitem", 2, -1),
        ("li", 5, 12),
        ("tag-article", 2, 8),
        ("tr", 3, 9),
        ("input-radio", 2, 3),
        ("tag-option", 1, 5),
    ] {
        assert_eq!(pair(&r, id), [Some(position), Some(size)], "{id}");
    }
    // A written role replaces the tag's; a checkbox is no set item, nor is
    // an `li` in a button (HTML's `span` there), a button outside a menu, a
    // button with an `href` (HTML's `<a>`), a link without one (a
    // `<button>`), a link with one (its URL decides), or a button in a
    // popover, under a computed role, with an empty role (which the web
    // writes, so its menu leaves it a button), or that a portal moves out
    // of a menu or into one.
    for bad in [
        "component App\n  view\n    ul\n      li role=\"presentation\" aria-posinset=1\n        text \"X\"\n",
        "component App\n  view\n    input type=\"checkbox\" aria-posinset=1\n",
        "component App\n  view\n    button\n      ul\n        li aria-posinset=1\n          text \"A\"\n",
        "component App\n  view\n    table role=\"grid\" aria-setsize=4\n",
        "component App\n  view\n    button \"Go\" aria-posinset=1\n",
        "component App\n  view\n    column role=\"menu\"\n      button \"Go\" href=\"/go\" aria-posinset=1\n",
        "component App\n  view\n    column role=\"menu\"\n      link aria-posinset=1\n        text \"Go\"\n",
        "component App\n  view\n    column role=\"menu\"\n      column popover=\"auto\" id=\"sub\"\n        button \"Go\" aria-posinset=1\n",
        "component App\n  state open = true\n  view\n    column role=\"menu\"\n      column popover=(open ? some(\"auto\") : none) id=\"sub\"\n        button \"Go\" aria-posinset=1\n",
        "component App\n  state wrap = true\n  view\n    column role=\"menu\"\n      column role=(wrap ? \"group\" : \"menuitem\")\n        button \"Go\" aria-posinset=1\n",
        "component App\n  state r = \"menu\"\n  view\n    column role=r\n      button \"Go\" aria-posinset=1\n",
        "component App\n  view\n    column role=\"menu\"\n      button \"Go\" role=\"\" aria-posinset=1\n",
        "component App\n  view\n    column role=\"menu\"\n      link href=\"/go\" aria-posinset=1\n        text \"Go\"\n",
        "component App\n  view\n    column\n      column id=\"out\"\n      column role=\"menu\"\n        box portal=\"out\"\n          button \"Cut\" aria-posinset=1\n",
        "component App\n  view\n    column\n      column role=\"menu\"\n        box id=\"slot\"\n      box portal=\"slot\"\n        button \"Cut\" aria-posinset=1\n",
    ] {
        let e = contract::compile(bad).unwrap_err().to_string();
        assert!(e.contains("lower-set-position-role"), "{bad}: {e}");
    }
}

/// A `list virtualized=true` numbers the root of each row, or else the
/// element its `swipeContent` names wherever a portal may leave it, whichever
/// component writes it; a set inside a row is the author's.
#[test]
fn a_virtualized_list_refuses_a_position_only_on_a_row_it_numbers() {
    for (label, body) in [
        (
            "row",
            "        text item role=\"option\" aria-posinset=1 aria-setsize=10",
        ),
        (
            "row component",
            "        Opt(label=item)\ncomponent Opt\n  props\n    label: string\n  view\n    text label role=\"option\" aria-posinset=40 aria-setsize=1000",
        ),
        (
            "swipe content",
            "        scroll swipeContent=`body-${item}` swipeTrailing=`act-${item}` overflow-x=\"scroll\" overflow-y=\"hidden\"\n          row id=`body-${item}` role=\"option\" aria-posinset=1 aria-setsize=10\n            text item\n          button id=`act-${item}`\n            text \"Delete\"",
        ),
        (
            "swipe content a computed name may give",
            "        scroll swipeContent=item swipeTrailing=\"act\" overflow-x=\"scroll\" overflow-y=\"hidden\"\n          row id=\"a\" role=\"option\" aria-posinset=40 aria-setsize=1000\n            text item\n          button id=\"act\"\n            text \"Delete\"",
        ),
    ] {
        let src = format!(
            "component App\n  state items = [\"a\"]\n  view\n    list virtualized=true role=\"listbox\" height=200\n      for item in items key=item\n{body}\n"
        );
        let error = contract::compile(&src).unwrap_err().to_string();
        assert!(
            error.contains("lower-set-position-virtualized")
                && error.contains("a `list virtualized=true` numbers its own rows"),
            "{label}: {error}"
        );
    }
    // An independent set inside a virtualized row is the author's, whichever
    // component writes it; so is a list that is not virtualized.
    for (label, src, expect) in [
        (
            "child-in-virtual",
            "component App\n  state items = [\"a\"]\n  view\n    list virtualized=true height=200\n      for item in items key=item\n        Child()\ncomponent Child\n  view\n    column role=\"listbox\" aria-label=\"Fruits\"\n      text \"Apple\" role=\"option\" aria-posinset=5 aria-setsize=100 testId=\"opt\"\n",
            [Some(5), Some(100)],
        ),
        (
            "nested",
            "component App\n  state items = [\"a\"]\n  view\n    list virtualized=true height=200\n      for item in items key=item\n        column\n          row role=\"tablist\"\n            button \"One\" role=\"tab\" aria-posinset=3 aria-setsize=9 testId=\"opt\"\n",
            [Some(3), Some(9)],
        ),
        (
            "child-derive-virtual-nested",
            "component App\n  view\n    Child()\ncomponent Child\n  derive v = true\n  state items = [\"a\"]\n  view\n    list virtualized=v height=200\n      for item in items key=item\n        column\n          text item role=\"option\" aria-posinset=40 testId=\"opt\"\n",
            [Some(40), None],
        ),
        (
            "slot-fill-in-virtual",
            "component App\n  state items = [\"a\"]\n  view\n    list virtualized=true height=200\n      for item in items key=item\n        Wrap()\n          text item role=\"option\" aria-posinset=1 testId=\"opt\"\ncomponent Wrap\n  slot\n  view\n    column\n      children\n",
            [Some(1), None],
        ),
        (
            "slot-fill-in-child-derived-virtual",
            "component App\n  view\n    Child()\ncomponent Child\n  derive v = true\n  state items = [\"a\"]\n  view\n    list virtualized=v height=200\n      for item in items key=item\n        Wrap()\n          text item role=\"option\" aria-posinset=40 testId=\"opt\"\ncomponent Wrap\n  slot\n  view\n    column\n      children\n",
            [Some(40), None],
        ),
        (
            "same id outside the row",
            "component App\n  state items = [\"a\"]\n  view\n    column\n      list virtualized=true height=200\n        for item in items key=item\n          scroll swipeContent=item swipeTrailing=`act-${item}` overflow-x=\"scroll\" overflow-y=\"hidden\"\n            row id=item\n              text item\n            button id=`act-${item}`\n              text \"Delete\"\n      column role=\"listbox\"\n        for item in items key=item\n          text item id=item role=\"option\" aria-posinset=40 testId=\"opt\"\n",
            [Some(40), None],
        ),
        (
            "empty swipe content",
            "component App\n  state items = [\"a\"]\n  view\n    list virtualized=true height=200\n      for item in items key=item\n        column swipeContent=\"\"\n          column role=\"listbox\"\n            text item id=item role=\"option\" aria-posinset=2 testId=\"opt\"\n",
            [Some(2), None],
        ),
        (
            "a for in fixed content",
            "component App\n  state show = true\n  state tabs = [\"All\"]\n  state items = [\"a\"]\n  view\n    list virtualized=true appearance=\"none\" height=200\n      if show\n        row role=\"tablist\"\n          for tab in tabs key=tab\n            button tab role=\"tab\" aria-posinset=1 aria-setsize=2 testId=\"opt\"\n      for item in items key=item\n        text item\n",
            [Some(1), Some(2)],
        ),
        (
            "an id a template's text rules out",
            "component App\n  state items = [\"a\"]\n  view\n    list virtualized=true role=\"listbox\" height=200\n      for item in items key=item\n        scroll swipeContent=`body-${item}` swipeTrailing=`act-${item}` overflow-x=\"scroll\" overflow-y=\"hidden\"\n          column id=`body-${item}` role=\"listbox\"\n            text item id=`opt-${item}` role=\"option\" aria-posinset=2 testId=\"opt\"\n          button id=`act-${item}`\n            text \"Delete\"\n",
            [Some(2), None],
        ),
        (
            "a role the list does not number",
            "component App\n  state items = [\"a\"]\n  view\n    list virtualized=true role=\"feed\" height=200\n      for item in items key=item\n        scroll swipeContent=item swipeTrailing=`act-${item}` overflow-x=\"scroll\" overflow-y=\"hidden\"\n          row role=\"tablist\"\n            button \"One\" id=item role=\"tab\" aria-posinset=3 aria-setsize=9 testId=\"opt\"\n          button id=`act-${item}`\n            text \"Delete\"\n",
            [Some(3), Some(9)],
        ),
        (
            "a portal into a box no row holds",
            "component App\n  state items = [\"a\"]\n  view\n    column\n      column id=\"overlay\"\n      list virtualized=true role=\"listbox\" height=200\n        for item in items key=item\n          scroll swipeContent=item swipeTrailing=`act-${item}` overflow-x=\"scroll\" overflow-y=\"hidden\"\n            row id=`row-${item}`\n              text item\n            button id=`act-${item}`\n              text \"Delete\"\n      box portal=\"overlay\"\n        column role=\"listbox\"\n          text \"Apple\" id=\"apple\" role=\"option\" aria-posinset=3 testId=\"opt\"\n",
            [Some(3), None],
        ),
        (
            "a portal chain that ends outside every row",
            "component App\n  state items = [\"a\"]\n  view\n    column\n      column id=\"overlay\"\n      list virtualized=true role=\"listbox\" height=200\n        for item in items key=item\n          scroll swipeContent=\"apple\" swipeTrailing=\"act\" overflow-x=\"scroll\" overflow-y=\"hidden\"\n            row id=`row-${item}`\n              text item\n            button id=\"act\"\n              text \"Delete\"\n      column id=\"layer\" portal=\"overlay\"\n      box portal=\"layer\"\n        column role=\"listbox\"\n          text \"Apple\" id=\"apple\" role=\"option\" aria-posinset=3 testId=\"opt\"\n",
            [Some(3), None],
        ),
        (
            "swipe content under a root the feed numbers",
            "component App\n  state items = [\"a\"]\n  view\n    list virtualized=true role=\"feed\" height=200\n      for item in items key=item\n        scroll role=\"article\" swipeContent=\"body\" swipeTrailing=\"act\" overflow-x=\"scroll\" overflow-y=\"hidden\"\n          column id=\"body\" role=\"article\" aria-posinset=40 aria-setsize=1000 testId=\"opt\"\n            text item\n          button id=\"act\"\n            text \"Delete\"\n",
            [Some(40), Some(1000)],
        ),
        (
            "swipe content in a list, whose row's wrapper is numbered",
            "component App\n  state items = [\"a\"]\n  view\n    list virtualized=true height=200\n      for item in items key=item\n        scroll swipeContent=\"body\" swipeTrailing=\"act\" overflow-x=\"scroll\" overflow-y=\"hidden\"\n          column id=\"body\" role=\"listitem\" aria-posinset=4 testId=\"opt\"\n            text item\n          button id=\"act\"\n            text \"Delete\"\n",
            [Some(4), None],
        ),
        (
            "swipe content with a role no list numbers, under a computed role",
            "component App\n  state r = \"listbox\"\n  state items = [\"a\"]\n  view\n    list virtualized=true role=r height=200\n      for item in items key=item\n        scroll swipeContent=item swipeTrailing=\"act\" overflow-x=\"scroll\" overflow-y=\"hidden\"\n          column role=\"tree\"\n            text item id=item role=\"treeitem\" aria-posinset=2 aria-setsize=9 testId=\"opt\"\n          button id=\"act\"\n            text \"Delete\"\n",
            [Some(2), Some(9)],
        ),
        (
            "an article under a computed role whose root is an article",
            "component App\n  state r = \"feed\"\n  state items = [\"a\"]\n  view\n    list virtualized=true role=r height=200\n      for item in items key=item\n        scroll role=\"article\" swipeContent=\"body\" swipeTrailing=\"act\" overflow-x=\"scroll\" overflow-y=\"hidden\"\n          column id=\"body\" role=\"article\" aria-posinset=40 aria-setsize=1000 testId=\"opt\"\n            text item\n          button id=\"act\"\n            text \"Delete\"\n",
            [Some(40), Some(1000)],
        ),
        (
            "a tr that writes no role, under a grid",
            "component App\n  state items = [\"a\"]\n  view\n    list virtualized=true role=\"grid\" height=200\n      for item in items key=item\n        scroll swipeContent=\"body\" swipeTrailing=\"act\" overflow-x=\"scroll\" overflow-y=\"hidden\"\n          table\n            tr id=\"body\" aria-posinset=40 aria-setsize=1000 testId=\"opt\"\n              td\n                text item\n          button id=\"act\"\n            text \"Delete\"\n",
            [Some(40), Some(1000)],
        ),
        (
            "a destination only in the other arm of an if",
            "component App\n  state on = false\n  state items = [\"a\"]\n  view\n    column\n      if on\n        list virtualized=true role=\"listbox\" height=200\n          for item in items key=item\n            scroll swipeContent=\"body\" swipeTrailing=\"act\" overflow-x=\"scroll\" overflow-y=\"hidden\"\n              column\n                column id=\"slot\"\n              button id=\"act\"\n                text \"Delete\"\n      else\n        column id=\"slot\"\n        box portal=\"slot\"\n          text \"Apple\" id=\"body\" role=\"option\" aria-posinset=40 testId=\"opt\"\n",
            [Some(40), None],
        ),
        (
            "an id only on a button, which receives nothing",
            "component App\n  state items = [\"a\"]\n  view\n    column\n      list virtualized=true role=\"listbox\" height=200\n        for item in items key=item\n          scroll swipeContent=\"body\" swipeTrailing=item overflow-x=\"scroll\" overflow-y=\"hidden\"\n            column\n              text item\n            button id=item\n              text \"Delete\"\n      column id=\"out\"\n      box portal=\"out\"\n        text \"Apple\" id=\"body\" role=\"option\" aria-posinset=40 testId=\"opt\"\n",
            [Some(40), None],
        ),
        (
            "a menu item under a root whose role is a constant template",
            "component App\n  state items = [\"a\"]\n  view\n    list virtualized=true role=\"menu\" height=200\n      for item in items key=item\n        button role=`button` swipeContent=\"body\"\n          box id=\"body\" role=\"menuitem\" aria-posinset=40 aria-setsize=1000 testId=\"opt\"\n",
            [Some(40), Some(1000)],
        ),
        (
            "a menu item under a root whose role branches are all numbered by the menu",
            "component App\n  state checkable = true\n  state items = [\"a\"]\n  view\n    list virtualized=true role=\"menu\" height=200\n      for item in items key=item\n        column role=(checkable ? \"menuitemcheckbox\" : \"menuitem\") swipeContent=\"body\"\n          box id=\"body\" role=\"menuitem\" aria-posinset=5 aria-setsize=10 testId=\"opt\"\n",
            [Some(5), Some(10)],
        ),
        (
            "a nested feed article whose id matches neither branch of swipeContent",
            "component App\n  state first = true\n  state items = [\"a\"]\n  view\n    list virtualized=true role=\"feed\" height=200\n      for item in items key=item\n        scroll swipeContent=(first ? \"front\" : \"back\") swipeTrailing=\"act\" overflow-x=\"scroll\" overflow-y=\"hidden\"\n          column\n            article id=\"related\" aria-posinset=5 aria-setsize=20 testId=\"opt\"\n              text item\n          button id=\"act\"\n            text \"Delete\"\n",
            [Some(5), Some(20)],
        ),
        (
            "a portal target with popover=\"auto\" in a row cannot receive content",
            "component App\n  state dest = \"slot\"\n  state items = [\"a\"]\n  view\n    column\n      list virtualized=true role=\"listbox\" height=200\n        for item in items key=item\n          scroll swipeContent=\"body\" swipeTrailing=\"act\" overflow-x=\"scroll\" overflow-y=\"hidden\"\n            column\n              column id=\"slot\" popover=\"auto\"\n            button id=\"act\"\n              text \"Delete\"\n      box portal=dest\n        text \"Apple\" id=\"body\" role=\"option\" aria-posinset=40 testId=\"opt\"\n",
            [Some(40), None],
        ),
        (
            "a tab under a computed role whose arms number no tabs",
            "component App\n  state mode = true\n  state items = [\"a\"]\n  view\n    list virtualized=true role=(mode ? \"listbox\" : \"grid\") height=200\n      for item in items key=item\n        scroll swipeContent=item swipeTrailing=\"act\" overflow-x=\"scroll\" overflow-y=\"hidden\"\n          row role=\"tablist\"\n            button \"One\" id=item role=\"tab\" aria-posinset=3 aria-setsize=9 testId=\"opt\"\n          button id=\"act\"\n            text \"Delete\"\n",
            [Some(3), Some(9)],
        ),
        (
            "a portal chain whose first box is in the other arm from the row",
            "component App\n  state on = false\n  state items = [\"a\"]\n  view\n    column\n      column id=\"mid\" portal=\"end\"\n      if on\n        column id=\"start\" portal=\"mid\"\n        column id=\"end\"\n      else\n        list virtualized=true role=\"listbox\" height=200\n          for item in items key=item\n            scroll swipeContent=\"body\" swipeTrailing=\"act\" overflow-x=\"scroll\" overflow-y=\"hidden\"\n              column\n                column id=\"end\"\n              button id=\"act\"\n                text \"Delete\"\n      box portal=\"start\"\n        text \"Apple\" id=\"body\" role=\"option\" aria-posinset=40 testId=\"opt\"\n",
            [Some(40), None],
        ),
        (
            "child-prop-virtual-false",
            "component App\n  view\n    VList(v=false)\ncomponent VList\n  props\n    v: bool\n  state items = [\"a\"]\n  view\n    list virtualized=v height=200\n      for item in items key=item\n        text item role=\"option\" aria-posinset=40 aria-setsize=1000 testId=\"opt\"\n",
            [Some(40), Some(1000)],
        ),
    ] {
        assert_eq!(pair(&boot(src), "opt"), expect, "{label}");
    }
    // A row's root is refused however the list or the row is written: in a
    // child, through a derive, a prop or a slot.
    for (label, src) in [
        (
            "child-own-virtual",
            "component App\n  view\n    Child()\ncomponent Child\n  state items = [\"a\"]\n  view\n    list virtualized=true height=200\n      for item in items key=item\n        text item role=\"option\" aria-posinset=1\n",
        ),
        (
            "child-derive-virtual",
            "component App\n  view\n    Child()\ncomponent Child\n  derive v = true\n  state items = [\"a\"]\n  view\n    list virtualized=v height=200\n      for item in items key=item\n        text item role=\"option\" aria-posinset=40 aria-setsize=1000\n",
        ),
        (
            "child-in-derived-virtual",
            "component App\n  view\n    Outer()\ncomponent Outer\n  derive v = true\n  state items = [\"a\"]\n  view\n    list virtualized=v height=200\n      for item in items key=item\n        Inner()\ncomponent Inner\n  view\n    text \"Apple\" role=\"option\" aria-posinset=5 aria-setsize=100\n",
        ),
        (
            "child-prop-virtual-true",
            "component App\n  view\n    VList(v=true)\ncomponent VList\n  props\n    v: bool\n  state items = [\"a\"]\n  view\n    list virtualized=v height=200\n      for item in items key=item\n        text item role=\"option\" aria-posinset=40 aria-setsize=1000\n",
        ),
        (
            "child-prop-virtual-mixed-calls",
            "component App\n  view\n    column\n      VList(v=false)\n      VList(v=true)\ncomponent VList\n  props\n    v: bool\n  state items = [\"a\"]\n  view\n    list virtualized=v height=200\n      for item in items key=item\n        text item role=\"option\" aria-posinset=40\n",
        ),
        (
            "swipe content a portal may move into a row",
            "component App\n  state items = [\"a\"]\n  view\n    column\n      list virtualized=true role=\"listbox\" height=200\n        for item in items key=item\n          scroll swipeContent=\"body\" swipeTrailing=\"act\" overflow-x=\"scroll\" overflow-y=\"hidden\"\n            column\n              column id=`slot-${item}`\n            button id=\"act\"\n              text \"Delete\"\n      box portal=\"slot-a\"\n        text \"Apple\" id=\"body\" role=\"option\" aria-posinset=40\n",
        ),
        (
            "swipe content a portal may move into another row's arm of an if",
            "component App\n  state xs = [\"a\", \"b\"]\n  state items = [\"a\"]\n  view\n    column\n      for x in xs key=x\n        if x == \"a\"\n          list virtualized=true role=\"listbox\" height=200\n            for item in items key=item\n              scroll swipeContent=\"body\" swipeTrailing=\"act\" overflow-x=\"scroll\" overflow-y=\"hidden\"\n                column\n                  column id=\"slot\"\n                button id=\"act\"\n                  text \"Delete\"\n        else\n          box portal=\"slot\"\n            text \"Apple\" id=\"body\" role=\"option\" aria-posinset=40\n",
        ),
        (
            "swipe content a portal chain may move into a row",
            "component App\n  state on = false\n  state items = [\"a\"]\n  view\n    column\n      column id=\"mid\" portal=\"end\"\n      column id=\"start\" portal=\"mid\"\n      if on\n        column id=\"end\"\n      else\n        list virtualized=true role=\"listbox\" height=200\n          for item in items key=item\n            scroll swipeContent=\"body\" swipeTrailing=\"act\" overflow-x=\"scroll\" overflow-y=\"hidden\"\n              column\n                column id=\"end\"\n              button id=\"act\"\n                text \"Delete\"\n      box portal=\"start\"\n        text \"Apple\" id=\"body\" role=\"option\" aria-posinset=40\n",
        ),
        (
            "swipe content a portal may move into a toolbar's spacer in a row",
            "component App\n  state items = [\"a\"]\n  view\n    column\n      list virtualized=true role=\"listbox\" height=200\n        for item in items key=item\n          scroll swipeContent=\"body\" swipeTrailing=\"act\" overflow-x=\"scroll\" overflow-y=\"hidden\"\n            row role=\"toolbar\"\n              spacer id=\"slot\"\n            button id=\"act\"\n              text \"Delete\"\n      box portal=\"slot\"\n        text \"Apple\" id=\"body\" role=\"option\" aria-posinset=40\n",
        ),
        (
            "swipe content a portal may move into a box with popover=none in a row",
            "component App\n  state items = [\"a\"]\n  view\n    column\n      list virtualized=true role=\"listbox\" height=200\n        for item in items key=item\n          scroll swipeContent=\"body\" swipeTrailing=\"act\" overflow-x=\"scroll\" overflow-y=\"hidden\"\n            column\n              column id=\"slot\" popover=none\n            button id=\"act\"\n              text \"Delete\"\n      box portal=\"slot\"\n        text \"Apple\" id=\"body\" role=\"option\" aria-posinset=40 aria-setsize=1000\n",
        ),
        (
            "swipe content a portal may move into a box with an optional popover in a row",
            "component App\n  state open = true\n  state items = [\"a\"]\n  view\n    column\n      list virtualized=true role=\"listbox\" height=200\n        for item in items key=item\n          scroll swipeContent=\"body\" swipeTrailing=\"act\" overflow-x=\"scroll\" overflow-y=\"hidden\"\n            column\n              column id=\"slot\" popover=(open ? some(\"auto\") : none)\n            button id=\"act\"\n              text \"Delete\"\n      box portal=\"slot\"\n        text \"Apple\" id=\"body\" role=\"option\" aria-posinset=40 aria-setsize=1000\n",
        ),
        (
            "swipe content under a menu row root where one role branch is unnumbered",
            "component App\n  state checkable = true\n  state items = [\"a\"]\n  view\n    list virtualized=true role=\"menu\" height=200\n      for item in items key=item\n        column role=(checkable ? \"menuitemcheckbox\" : \"group\") swipeContent=\"body\"\n          box id=\"body\" role=\"menuitem\" aria-posinset=5\n",
        ),
        (
            "swipe content whose id matches one branch of a conditional swipeContent",
            "component App\n  state first = true\n  state second = true\n  state items = [\"a\"]\n  view\n    list virtualized=true role=\"feed\" height=200\n      for item in items key=item\n        scroll swipeContent=(first ? \"front\" : \"back\") swipeTrailing=\"act\" overflow-x=\"scroll\" overflow-y=\"hidden\"\n          column\n            article id=(second ? \"back\" : \"related\") aria-posinset=5\n              text item\n          button id=\"act\"\n            text \"Delete\"\n",
        ),
        (
            "a radio input whose type is a constant template",
            "component App\n  state items = [\"a\"]\n  view\n    list virtualized=true role=\"radiogroup\" height=200\n      for item in items key=item\n        scroll swipeContent=\"body\" swipeTrailing=\"act\" overflow-x=\"scroll\" overflow-y=\"hidden\"\n          input type=`radio` id=\"body\" aria-label=\"Pick\" aria-posinset=40 aria-setsize=1000\n          button id=\"act\"\n            text \"Delete\"\n",
        ),
        (
            "a menu's button whose role is a constant template",
            "component App\n  state items = [\"a\"]\n  view\n    list virtualized=true role=\"menu\" height=200\n      for item in items key=item\n        scroll swipeContent=\"body\" swipeTrailing=\"act\" overflow-x=\"scroll\" overflow-y=\"hidden\"\n          button \"Cut\" id=\"body\" role=`button` aria-posinset=40 aria-setsize=1000\n          button id=\"act\"\n            text \"Delete\"\n",
        ),
        (
            "a tab under a computed role one of whose arms numbers tabs",
            "component App\n  state mode = true\n  state items = [\"a\"]\n  view\n    list virtualized=true role=(mode ? \"listbox\" : \"tablist\") height=200\n      for item in items key=item\n        scroll swipeContent=item swipeTrailing=\"act\" overflow-x=\"scroll\" overflow-y=\"hidden\"\n          row\n            button \"One\" id=item role=\"tab\" aria-posinset=3\n          button id=\"act\"\n            text \"Delete\"\n",
        ),
        (
            "a tr whose role is row, under a grid",
            "component App\n  state items = [\"a\"]\n  view\n    list virtualized=true role=\"grid\" height=200\n      for item in items key=item\n        scroll swipeContent=\"body\" swipeTrailing=\"act\" overflow-x=\"scroll\" overflow-y=\"hidden\"\n          table\n            tr id=\"body\" role=\"row\" aria-posinset=40\n              td\n                text item\n          button id=\"act\"\n            text \"Delete\"\n",
        ),
        (
            "an option under a computed role whose root is an article",
            "component App\n  state r = \"feed\"\n  state items = [\"a\"]\n  view\n    list virtualized=true role=r height=200\n      for item in items key=item\n        scroll role=\"article\" swipeContent=\"body\" swipeTrailing=\"act\" overflow-x=\"scroll\" overflow-y=\"hidden\"\n          row id=\"body\" role=\"option\" aria-posinset=40\n            text item\n          button id=\"act\"\n            text \"Delete\"\n",
        ),
        (
            "swipe content a portal may leave in the row",
            "component App\n  state items = [\"a\"]\n  view\n    column\n      column id=\"overlay\"\n      list virtualized=true role=\"listbox\" height=200\n        for item in items key=item\n          column swipeContent=\"body\"\n            row id=\"body\" role=\"option\" portal=\"overlay\" aria-posinset=40 aria-setsize=1000\n              text item\n",
        ),
        (
            "swipe content in a box whose portal the web ignores",
            "component App\n  state r = \"tabpanel\"\n  state items = [\"a\"]\n  view\n    column\n      column id=\"overlay\"\n      list virtualized=true role=\"listbox\" height=200\n        for item in items key=item\n          column swipeContent=\"body\"\n            box portal=\"overlay\" role=r\n              text item id=\"body\" role=\"option\" aria-posinset=40 aria-setsize=1000\n",
        ),
        (
            "swipe content under a computed role",
            "component App\n  state r = \"listbox\"\n  state items = [\"a\"]\n  view\n    list virtualized=true role=r height=200\n      for item in items key=item\n        scroll swipeContent=\"body\" swipeTrailing=\"act\" overflow-x=\"scroll\" overflow-y=\"hidden\"\n          row id=\"body\" role=\"option\" aria-posinset=40\n            text item\n          button id=\"act\"\n            text \"Delete\"\n",
        ),
        (
            "swipe content in a nested list's fixed content",
            "component App\n  state items = [\"a\"]\n  state sub = [\"x\"]\n  view\n    list virtualized=true role=\"listbox\" height=200\n      for item in items key=item\n        scroll swipeContent=\"body\" swipeTrailing=\"act\" overflow-x=\"scroll\" overflow-y=\"hidden\"\n          list virtualized=true appearance=\"none\" height=80\n            text \"fixed\" id=\"body\" role=\"option\" aria-posinset=5 aria-setsize=10\n            for s in sub key=s\n              text s\n          button id=\"act\"\n            text \"Del\"\n",
        ),
        (
            "slot-fill-into-virtual-wrapper",
            "component App\n  view\n    Wrap()\n      text \"Apple\" role=\"option\" aria-posinset=5 aria-setsize=100\ncomponent Wrap\n  slot\n  derive v = true\n  state items = [\"a\"]\n  view\n    list virtualized=v height=200\n      for item in items key=item\n        children\n",
        ),
    ] {
        let error = contract::compile(src).unwrap_err().to_string();
        assert!(
            error.contains("lower-set-position-virtualized"),
            "{label}: {error}"
        );
    }
}

/// Portal destinations that cannot reach a virtualized swipe row never spend
/// the portal walk's traversal limit, even past 4,096 sibling boxes.
#[test]
fn many_unrelated_portal_destinations_never_trip_the_virtualized_limit() {
    use std::fmt::Write;
    let mut no_list = String::from("component App\n  state dest = \"b0\"\n  view\n    column\n");
    for i in 0..4097 {
        let _ = writeln!(no_list, "      box id=\"b{i}\"");
    }
    no_list.push_str(
        "      box portal=dest\n        text \"Apple\" id=\"opt\" role=\"option\" aria-posinset=5 aria-setsize=100 testId=\"opt\"\n",
    );
    assert_eq!(pair(&boot(&no_list), "opt"), [Some(5), Some(100)]);

    let mut with_list = String::from(
        "component App\n  state dest = \"b0\"\n  state items = [\"a\"]\n  view\n    column\n",
    );
    with_list.push_str(
        "      list virtualized=true role=\"listbox\" height=200\n        for item in items key=item\n          scroll swipeContent=\"body\" swipeTrailing=\"act\" overflow-x=\"scroll\" overflow-y=\"hidden\"\n            column\n              column id=\"slot\"\n            button id=\"act\"\n              text \"Delete\"\n",
    );
    for i in 0..4097 {
        let _ = writeln!(with_list, "      box id=\"b{i}\" portal=dest");
    }
    with_list.push_str(
        "      box portal=dest\n        text \"Apple\" id=\"other\" role=\"option\" aria-posinset=5 aria-setsize=100 testId=\"opt\"\n",
    );
    assert_eq!(pair(&boot(&with_list), "opt"), [Some(5), Some(100)]);
}

/// A role or a `type` a component is given is read in each instance, as the
/// literal it is given; a computed role admits neither.
#[test]
fn a_role_a_component_is_given_is_read_in_each_instance() {
    let r = boot(
        "component App\n  view\n    column\n      Child(r=\"option\")\n      Choice(kind=\"radio\")\n      Tab(r=\"tab\")\n      Grid(r=\"grid\")\n      Menu(r=\"menu\")\n      column role=`menu`\n        button \"Copy\" aria-posinset=2 testId=\"folded\"\ncomponent Child\n  props\n    r: string\n  view\n    text \"Apple\" role=r aria-posinset=5 testId=\"child\"\ncomponent Choice\n  props\n    kind: string\n  view\n    input type=kind checked=false aria-posinset=2 aria-setsize=3 testId=\"radio\"\ncomponent Tab\n  props\n    r: enum<\"tab\", \"option\">\n  view\n    text \"One\" role=r aria-posinset=3 testId=\"enum\"\ncomponent Grid\n  props\n    r: enum<\"grid\", \"table\">\n  view\n    column role=r aria-rowcount=10 testId=\"grid\"\ncomponent Menu\n  props\n    r: enum<\"menu\", \"listbox\">\n  view\n    column role=r\n      button \"Cut\" aria-posinset=1 testId=\"menu\"\n",
    );
    assert_eq!(pair(&r, "child"), [Some(5), None]);
    assert_eq!(pair(&r, "radio"), [Some(2), Some(3)]);
    assert_eq!(pair(&r, "enum"), [Some(3), None]);
    assert_eq!(int(&r, "grid", PropId::AccessibilityRowCount), Some(10));
    assert_eq!(pair(&r, "menu"), [Some(1), None]);
    assert_eq!(pair(&r, "folded"), [Some(2), None]);
    for bad in [
        "component App\n  view\n    Child(r=\"button\")\ncomponent Child\n  props\n    r: string\n  view\n    text \"Apple\" role=r aria-posinset=5\n",
        "component App\n  state r = \"option\"\n  view\n    Child(r=r)\ncomponent Child\n  props\n    r: string\n  view\n    text \"Apple\" role=r aria-posinset=5\n",
    ] {
        let error = contract::compile(bad).unwrap_err().to_string();
        assert!(
            error.contains("lower-set-position-role") && error.contains("a literal `role` of"),
            "{bad}: {error}"
        );
    }
}

#[test]
fn a_row_number_is_written_on_a_table_a_grid_and_a_row() {
    let r = boot(
        r#"component App
  state count = 100
  state index = 40
  view
    column
      table aria-rowcount=count testId="table"
        tr aria-rowindex=index testId="tr"
          td
            text "A"
      table role="grid" aria-rowcount=0 testId="table-grid"
      column role="grid" aria-rowcount=250 testId="grid"
        row role="row" aria-rowindex=12 testId="row"
          text "Cell" role="gridcell"
      column role="treegrid" aria-rowcount=80 testId="treegrid"
      column role="table" aria-rowcount=15 testId="box-table"
"#,
    );
    let count = PropId::AccessibilityRowCount;
    let index = PropId::AccessibilityRowIndex;
    assert_eq!(int(&r, "table", count), Some(100));
    assert_eq!(int(&r, "tr", index), Some(40));
    assert_eq!(int(&r, "table-grid", count), Some(0));
    assert_eq!(int(&r, "grid", count), Some(250));
    assert_eq!(int(&r, "row", index), Some(12));
    assert_eq!(int(&r, "treegrid", count), Some(80));
    assert_eq!(int(&r, "box-table", count), Some(15));

    for (bad, diagnostic, says) in [
        ("    table aria-rowcount=-1", "lower-attr-value", "given -1 (ARIA's unknown count, which UIKit's and AppKit's row counts cannot say)"),
        ("    table aria-rowcount=-2", "lower-attr-value", "from 0 to 2147483647; given -2"),
        ("    table\n      tr aria-rowindex=0", "lower-attr-value", "from 1 to 2147483647; given 0"),
        ("    table\n      tr aria-rowindex=1.5", "lower-attr-value", "given 1.5"),
        ("    table aria-rowcount=\"10\"", "lower-attr-type", "this expression is `string`"),
        ("    column aria-rowcount=10", "lower-row-number-role", "only on a `table` or an element with a literal `role` of `table`, `grid` or `treegrid`"),
        ("    table role=\"presentation\" aria-rowcount=10", "lower-row-number-role", "aria-rowcount"),
        ("    table\n      tr\n        td aria-rowindex=2", "lower-row-number-role", "only on a `tr` or an element with a literal `role` of `row`"),
        ("    text \"Hi\"\ncomponent Unused\n  view\n    table aria-rowcount=-1", "lower-attr-value", "given -1"),
        ("    Tbl(n=-1)\ncomponent Tbl\n  props\n    n: number\n  view\n    table aria-rowcount=n", "lower-attr-value", "given -1"),
        ("    Tbl(n=10, bad=-3)\ncomponent Tbl\n  props\n    n: number\n    bad: number\n  state ok = true\n  view\n    table aria-rowcount=(ok ? n : bad)", "lower-attr-value", "given -3"),
        ("    table\n      Row(idx=1.5)\ncomponent Row\n  props\n    idx: number\n  view\n    tr aria-rowindex=idx", "lower-attr-value", "given 1.5"),
        ("    Item(pos=0)\ncomponent Item\n  props\n    pos: number\n  view\n    text \"Apple\" role=\"option\" aria-posinset=pos", "lower-attr-value", "from 1 to 2147483647; given 0"),
    ] {
        let e = contract::compile(&format!("component App\n  view\n{bad}\n"))
            .unwrap_err()
            .to_string();
        assert!(e.contains(diagnostic) && e.contains(says), "{bad}: {e}");
    }
}

/// The terminal reports neither, and says why: a grid built from boxes has
/// no native table, and the terminal has no accessibility tree.
#[test]
fn the_terminal_refuses_a_row_number_with_the_reason_for_its_element() {
    let table = terminal_errors(
        "row-numbers-table",
        "component App\n  view\n    table aria-rowcount=100\n      tr aria-rowindex=40\n        td\n          text \"A\"\n",
    );
    for name in ["aria-rowcount", "aria-rowindex"] {
        let says = format!("`{name}` is refused on terminal: the terminal has no accessibility tree to report a written position or count");
        assert!(table.contains(&says), "{table}");
    }
    assert!(table.contains("lower-row-number-host"), "{table}");
    let grid = terminal_errors(
        "row-numbers-grid",
        "component App\n  view\n    column role=\"grid\" aria-rowcount=100\n      row role=\"row\" aria-rowindex=40\n        text \"A\" role=\"gridcell\"\n",
    );
    for name in ["aria-rowcount", "aria-rowindex"] {
        let says = format!("`{name}` is refused on terminal: a native host presents only a real `table` as a table");
        assert!(grid.contains(&says), "{grid}");
    }
    let set = terminal_errors(
        "set-positions-terminal",
        "component App\n  view\n    column role=\"listbox\" aria-label=\"Fruits\"\n      text \"Apple\" role=\"option\" aria-posinset=5 aria-setsize=100\n",
    );
    for name in ["aria-posinset", "aria-setsize"] {
        let says =
            format!("`{name}` is refused on terminal: the terminal has no accessibility tree");
        assert!(set.contains(&says), "{set}");
    }
    assert!(set.contains("lower-set-position-host"), "{set}");
}

#[test]
fn an_aria_name_ruled_out_says_why_and_what_to_write() {
    for (name, says) in [
        (
            "aria-owns",
            "no native host has a property that re-parents it",
        ),
        ("aria-autocomplete", "docs/recipes/combobox.md"),
        (
            "aria-colcount",
            "each host counts the columns a table mounts",
        ),
        (
            "aria-colindex",
            "each host counts the columns a table mounts",
        ),
        (
            "aria-colindextext",
            "each host counts the columns a table mounts",
        ),
        ("aria-rowindextext", "write it as `aria-rowindex`"),
    ] {
        let e = contract::compile(&format!("component App\n  view\n    column {name}=\"x\"\n"))
            .unwrap_err()
            .to_string();
        let ruled = format!("`{name}` is ARIA's, and Contract does not carry it: ");
        assert!(e.contains(&ruled) && e.contains(says), "{name}: {e}");
    }
}
