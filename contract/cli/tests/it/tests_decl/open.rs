use super::*;

#[test]
fn a_test_asserts_that_a_popover_or_dialog_is_open_or_closed() {
    let src = "test \"t\"\n  expect closed \"menu\"\n  tap \"launch\"\n  expect open \"menu\"\n";
    let tests = contract::tests(src).unwrap();
    let steps = &tests[0].steps;
    assert!(matches!(&steps[0], Step::ExpectOpen { target, open: false, .. } if target == "menu"));
    assert!(matches!(&steps[2], Step::ExpectOpen { target, open: true, .. } if target == "menu"));
    let json = contract::tests_json(&tests);
    assert!(
        json.contains("{\"op\":\"expect-open\",\"target\":\"menu\",\"open\":false,\"line\":2}"),
        "{json}"
    );
    assert!(
        json.contains("{\"op\":\"expect-open\",\"target\":\"menu\",\"open\":true,\"line\":4}"),
        "{json}"
    );
    for (src, line) in [
        ("test \"t\"\n  expect open menu\n", 2),
        ("test \"t\"\n  expect closed\n", 2),
        ("test \"t\"\n  expect open \"a\" \"b\"\n", 2),
    ] {
        let e = contract::tests(src).unwrap_err();
        assert_eq!(e.span.line, line, "{src}: {e}");
    }
    let hint = contract::tests("test \"t\"\n  expect close \"menu\"\n").unwrap_err();
    assert!(hint.message.contains("expect closed"), "{hint}");
}
