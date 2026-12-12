//! @ref LLP 1013.002 D6 — a `portal` mover whose shown parent changes is held
//! before the batch's destroys and lists, and one shown nowhere stays held.
use exact_runner::Event;

const APP: &str = r#"component App
  state tab = "other"
  state count = 0
  action show
    tab = "card"
  action hide
    tab = "other"
  action add
    count = count + 1
  view
    column testId="declaration"
      button "Show" press=show testId="show"
      button "Hide" press=hide testId="hide"
      button `${count}` press=add testId="add"
      if tab == "card"
        box id="card" testId="card" width=80 height=60
      column portal="card" testId="mover"
        video "assets/motion.mp4" autoplay=true muted=true
"#;

#[test]
fn a_movers_element_waits_in_the_holder_until_a_list_shows_it() {
    let plan = contract::compile(APP).unwrap();
    let (mut host, boot) = crate::Host::boot(
        &plan.encode(),
        caltrain_data::Caltrain,
        Default::default(),
        "/",
    )
    .unwrap();
    let kernel = host.runner().kernel();
    let id = |name| {
        kernel
            .node_by_key(kernel.find_by_test_id(name)[0])
            .unwrap()
            .id
    };
    let [show, hide, add, mover, declaration] =
        ["show", "hide", "add", "mover", "declaration"].map(id);
    let at = |batch: &str, op: &str| batch.find(op).unwrap_or_else(|| panic!("{op} in {batch}"));
    // Hidden at boot: made, then held.
    let hold = format!("{{\"op\":\"hold\",\"movers\":[[{mover},null,{declaration}]]}}");
    assert!(at(&boot, &format!("{{\"op\":\"create\",\"id\":{mover},")) < at(&boot, &hold));
    // Shown: held to be taken by the card's list.
    let shown = host.dispatch(show, Event::Press);
    let card = {
        let kernel = host.runner().kernel();
        kernel
            .node_by_key(kernel.find_by_test_id("card")[0])
            .unwrap()
            .id
    };
    let to_card = format!("{{\"op\":\"hold\",\"movers\":[[{mover},{card},{declaration}]]}}");
    let list = format!("{{\"op\":\"children\",\"id\":{card},\"ids\":[{mover}]}}");
    assert!(at(&shown, &to_card) < at(&shown, &list), "{shown}");
    // A commit that moves nothing holds nothing.
    assert!(!host.dispatch(add, Event::Press).contains("\"op\":\"hold\""));
    // Hidden again: held before the card is destroyed.
    let hidden = host.dispatch(hide, Event::Press);
    let destroy = format!("{{\"op\":\"destroy\",\"id\":{card}}}");
    assert!(at(&hidden, &hold) < at(&hidden, &destroy), "{hidden}");
}

/// D1 before the runtime starts: the rendered page names a shown mover's
/// declaration parent, which its glue's focus replay follows; a JavaScript
/// page, built afresh around a mover, carries none.
#[test]
fn a_rendered_page_names_a_shown_movers_declaration_parent() {
    let shown = APP.replace(r#"state tab = "other""#, r#"state tab = "card""#);
    let plan = contract::compile(&shown).unwrap();
    let (host, _) = crate::Host::boot(
        &plan.encode(),
        caltrain_data::Caltrain,
        Default::default(),
        "/",
    )
    .unwrap();
    let kernel = host.runner().kernel();
    let id = |name| {
        kernel
            .node_by_key(kernel.find_by_test_id(name)[0])
            .unwrap()
            .id
    };
    let [mover, declaration, card] = ["mover", "declaration", "card"].map(id);
    assert_eq!(kernel.node(mover).unwrap().parent, Some(card));
    let page = host.document().unwrap().root;
    let tag = &page[page.find(&format!("data-view=\"{mover}\"")).unwrap()..];
    let tag = &tag[..tag.find('>').unwrap()];
    assert!(
        tag.contains(&format!("data-exact-declared=\"{declaration}\"")),
        "{tag}"
    );
    assert_eq!(page.matches("data-exact-declared").count(), 1, "{page}");
    let js = crate::document::project_for_js(host.runner(), "/")
        .unwrap()
        .root;
    assert!(!js.contains("data-exact-declared"), "{js}");
}
