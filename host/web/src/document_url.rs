//! URL admission shared by the projected document and its page head.

/// Whether `href` navigates somewhere the page allows: `navigableURL`'s one
/// scheme allowlist (http, https, mailto, tel), read the way the URL parser
/// reads a scheme — surrounding C0 controls and spaces stripped, tabs and
/// newlines removed anywhere, the scheme case-folded. A URL with no scheme is
/// relative to the page's https base; an http(s) authority whose host does
/// not parse is refused, as the parser's failure is (IDNA aside).
pub fn navigable(href: &str) -> bool {
    navigable_for(href, None)
}

/// Whether `href` navigates on a page served under `protocol` (`"http:"` or
/// `"https:"`; `None` defaults to `"https:"`, matching [`navigable`]).
pub fn navigable_for(href: &str, protocol: Option<&str>) -> bool {
    let url = parsed(href);
    if let Some(at) = scheme_end(&url) {
        let (scheme, rest) = (&url[..at], &url[at + 1..]);
        let is = |name: &str| scheme.eq_ignore_ascii_case(name);
        if is("mailto") || is("tel") {
            return true;
        }
        if !(is("http") || is("https")) {
            return false;
        }
        let two_slashes = rest
            .as_bytes()
            .get(..2)
            .is_some_and(|b| matches!(b[0], b'/' | b'\\') && matches!(b[1], b'/' | b'\\'));
        if !two_slashes {
            let base = protocol.unwrap_or("https:");
            if base
                .strip_suffix(':')
                .is_some_and(|p| p.eq_ignore_ascii_case(scheme))
            {
                // The base's own scheme reads the rest as relative
                // unless it starts with two slashes; another special scheme's
                // authority follows whatever slashes there are.
                return true;
            }
        }
        return authority_parses(rest);
    }
    // Relative: a leading pair of slashes (either way) starts an authority.
    let mut slashes = url.chars().take_while(|c| matches!(c, '/' | '\\'));
    if slashes.next().is_some() && slashes.next().is_some() {
        return authority_parses(&url);
    }
    true
}

/// Whether `href` navigates on either an `http:` or an `https:` page: used by
/// build-time JS templates that defer scheme-dependent validation to runtime `writeLinkHref`.
pub fn navigable_any(href: &str) -> bool {
    navigable_for(href, Some("http:")) || navigable_for(href, Some("https:"))
}

/// Whether `href`'s navigability differs between `http:` and `https:` pages
/// (for example `http:?section=home` or `https:#help`).
pub fn scheme_dependent_navigable(href: &str) -> bool {
    navigable_for(href, Some("http:")) != navigable_for(href, Some("https:"))
}

/// Whether an iframe in `sandbox` (its attribute, `None` when absent) shows
/// `src`: a [`navigable`] URL, or a `data:` document in a sandbox without
/// `allow-same-origin`, whose opaque origin cannot reach the page
/// (`navigation.js` `frameURL`, LLP 1020 §10). The browser splits the
/// sandbox on ASCII whitespace and reads its tokens case-insensitively.
pub fn frame_navigable(src: &str, sandbox: Option<&str>) -> bool {
    let opaque = sandbox.is_some_and(|s| {
        !s.split_ascii_whitespace()
            .any(|t| t.eq_ignore_ascii_case("allow-same-origin"))
    });
    let url = parsed(src);
    navigable(src)
        || opaque && scheme_end(&url).is_some_and(|at| url[..at].eq_ignore_ascii_case("data"))
}

/// Whether an iframe's literal `src` is resolved by the page's glue before
/// the browser sees it (`data-app-src`): the app's own file, or a URL with
/// no scheme or authority, as the URL parser reads it, whose query has a
/// value beginning `app:` (raw or percent-escaped), which a bundled page is
/// given as an object URL (LLP 1020.001 D7). Every such source resolves to
/// the page's own origin, so navigation.js `pageGivenFiles` admits it too;
/// `picker-glue.js` then decides which pages are given which files, and
/// writes any other source through the host's navigation policy.
pub fn frame_app_source(src: &str) -> bool {
    if src.starts_with("app:/") {
        return true;
    }
    let url = parsed(src);
    if scheme_end(&url).is_some()
        || url.starts_with(['/', '\\']) && url[1..].starts_with(['/', '\\'])
    {
        return false;
    }
    let before_fragment = url.split('#').next().unwrap_or_default();
    let Some((_, query)) = before_fragment.split_once('?') else {
        return false;
    };
    query.split('&').any(|pair| {
        pair.split_once('=').is_some_and(|(_, value)| {
            let value = value.to_ascii_lowercase();
            value.starts_with("app:") || value.starts_with("app%3a")
        })
    })
}

/// `href` as the URL parser reads it: surrounding C0 controls and spaces
/// stripped, tabs and newlines removed anywhere.
pub(super) fn parsed(href: &str) -> std::borrow::Cow<'_, str> {
    let trimmed = href.trim_matches(|c: char| c <= ' ');
    if trimmed.contains(['\t', '\n', '\r']) {
        trimmed
            .chars()
            .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
            .collect::<String>()
            .into()
    } else {
        trimmed.into()
    }
}

/// Whether `href` leaves the app on a page served under `protocol` (`"http:"`
/// or `"https:"`, or `None` when unknown): a network-path or `http(s)://` URL,
/// or a slashless `http(s):` URL with a path or host whose scheme is not known
/// to match `protocol` (`urls.js` `leavesApp`).
pub fn leaves_app_for(href: &str, protocol: Option<&str>) -> bool {
    let url = parsed(href);
    let (scheme, rest) = if url
        .get(..5)
        .is_some_and(|s| s.eq_ignore_ascii_case("http:"))
    {
        (Some("http:"), &url[5..])
    } else if url
        .get(..6)
        .is_some_and(|s| s.eq_ignore_ascii_case("https:"))
    {
        (Some("https:"), &url[6..])
    } else {
        (None, url.as_ref())
    };
    let two_slashes = rest
        .as_bytes()
        .get(..2)
        .is_some_and(|b| matches!(b[0], b'/' | b'\\') && matches!(b[1], b'/' | b'\\'));
    if two_slashes {
        return true;
    }
    let Some(scheme) = scheme else {
        return false;
    };
    if protocol.is_some_and(|protocol| scheme.eq_ignore_ascii_case(protocol)) {
        return false;
    }
    let after = rest.trim_start_matches(['/', '\\']);
    !after.is_empty() && !after.starts_with(['?', '#'])
}

/// Whether `href`'s [`leaves_app_for`] result differs between `http:` and `https:`.
pub fn scheme_dependent_href(href: &str) -> bool {
    leaves_app_for(href, Some("http:")) != leaves_app_for(href, Some("https:"))
}

/// Whether `href`'s written destination changes its [`leaves_app_for`] classification
/// under a non-root `host.web.base`: a leading pair of slashes containing a backslash
/// (`/\`, `\/`, `\\`), which `urls.js` `mountedHref` mounts as an app path under `/sub/`.
pub fn base_dependent_href(href: &str) -> bool {
    let url = parsed(href);
    let bytes = url.as_bytes();
    bytes.len() >= 2
        && matches!(bytes[0], b'/' | b'\\')
        && matches!(bytes[1], b'/' | b'\\')
        && (bytes[0] == b'\\' || bytes[1] == b'\\')
}

/// The normalized HTTP(S) protocol of an origin URL or protocol string (`"http:"` or `"https:"`).
pub(crate) fn origin_protocol(origin: Option<&str>) -> Option<&'static str> {
    let url = parsed(origin?);
    let scheme = &url[..scheme_end(&url)?];
    if scheme.eq_ignore_ascii_case("https") {
        Some("https:")
    } else if scheme.eq_ignore_ascii_case("http") {
        Some("http:")
    } else {
        None
    }
}

/// Mount an app-relative path against `/`, matching `urls.js` `mountedHref(value, "/")`.
pub(crate) fn mounted_href(value: &str) -> std::borrow::Cow<'_, str> {
    let href = parsed(value);
    if href.is_empty() || href.starts_with(['?', '#', '/', '\\']) || scheme_end(&href).is_some() {
        return value.into();
    }
    let mut path = exact_route::canonical(&href);
    if path.starts_with("//") {
        path.insert_str(0, "/.");
    }
    let fragment = exact_route::fragment_of(&href);
    if !fragment.is_empty() {
        path.push('#');
        path.push_str(&fragment);
    }
    path.into()
}

/// LLP 1007 §4: an HTML anchor's page-relative reference and its authored value.
pub(super) fn anchor_href(
    attrs: &mut Vec<(String, Option<String>)>,
    authored: &str,
    location: &str,
) {
    let href = parsed(authored);
    if !href.starts_with(['#', '?']) {
        attrs.push(("href".into(), Some(mounted_href(authored).into_owned())));
        return;
    }
    let mut resolved = exact_route::web_reference(location, &href);
    if resolved.starts_with("//") {
        resolved.insert_str(0, "/.");
    }
    attrs.push(("href".into(), Some(resolved)));
    attrs.push(("data-exact-href".into(), Some(authored.into())));
}

/// Where a scheme's `:` is: a letter, then letters, digits, `+`, `-` or
/// `.`, then `:`. `None` when the URL is relative.
fn scheme_end(url: &str) -> Option<usize> {
    for (at, b) in url.bytes().enumerate() {
        match b {
            b':' if at > 0 => return Some(at),
            b if b.is_ascii_alphabetic() => {}
            b if at > 0 && (b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.')) => {}
            _ => break,
        }
    }
    None
}

/// The special authority after any slashes: a host (a bracketed IPv6, an
/// IPv4 when its last label is numeric, or a domain free of forbidden code
/// points) and a port of at most 65535.
fn authority_parses(rest: &str) -> bool {
    let rest = rest.trim_start_matches(['/', '\\']);
    let authority = &rest[..rest.find(['/', '\\', '?', '#']).unwrap_or(rest.len())];
    let hostport = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let (host, port) = if let Some(inner) = hostport.strip_prefix('[') {
        let Some((v6, after)) = inner.split_once(']') else {
            return false;
        };
        if v6.parse::<std::net::Ipv6Addr>().is_err() {
            return false;
        }
        match after {
            "" => (hostport, None),
            p => match p.strip_prefix(':') {
                Some(port) => (hostport, Some(port)),
                None => return false,
            },
        }
    } else {
        match hostport.split_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (hostport, None),
        }
    };
    if port.is_some_and(|p| {
        !p.is_empty()
            && (!p.bytes().all(|b| b.is_ascii_digit())
                || p.parse::<u32>().map_or(true, |n| n > 65535))
    }) {
        return false;
    }
    if host.starts_with('[') {
        return true;
    }
    let decoded = percent_decoded(host);
    if decoded.is_empty()
        || decoded.chars().any(|c| {
            c <= ' '
                || c == '\u{7f}'
                || matches!(
                    c,
                    '#' | '%' | '/' | ':' | '<' | '>' | '?' | '@' | '[' | '\\' | ']' | '^' | '|'
                )
        })
    {
        return false;
    }
    // A host whose last label is a number is an IPv4 address and must be one.
    let labels: Vec<&str> = decoded.trim_end_matches('.').split('.').collect();
    let number = |label: &str| -> Option<u64> {
        let lower = label.to_ascii_lowercase();
        match lower.strip_prefix("0x") {
            Some("") => Some(0),
            Some(hex) => u64::from_str_radix(hex, 16).ok(),
            None if lower.len() > 1 && lower.starts_with('0') => {
                u64::from_str_radix(&lower[1..], 8).ok()
            }
            None => lower.parse().ok(),
        }
    };
    let last = labels.last().copied().unwrap_or_default();
    let numeric = !last.is_empty()
        && (last.bytes().all(|b| b.is_ascii_digit())
            || last
                .to_ascii_lowercase()
                .strip_prefix("0x")
                .is_some_and(|h| h.bytes().all(|b| b.is_ascii_hexdigit())));
    if !numeric {
        return true;
    }
    let Some(parts) = labels
        .iter()
        .map(|l| number(l))
        .collect::<Option<Vec<u64>>>()
    else {
        return false;
    };
    let (init, tail) = parts.split_at(parts.len() - 1);
    parts.len() <= 4
        && init.iter().all(|n| *n <= 255)
        && tail[0] < 256u64.pow(5 - parts.len() as u32)
}

/// `host`'s percent-escapes decoded as the host parser decodes them (bytes
/// that are not UTF-8 make it unparseable, as an empty host is).
fn percent_decoded(host: &str) -> String {
    let bytes = host.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        match (
            bytes[i],
            bytes.get(i + 1).and_then(|b| hex(*b)),
            bytes.get(i + 2).and_then(|b| hex(*b)),
        ) {
            (b'%', Some(h), Some(l)) => {
                out.push((h * 16 + l) as u8);
                i += 3;
            }
            (b, _, _) => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mounted_href_matches_urls_js() {
        for (input, expected) in [
            ("about", "/about"),
            ("guide/7", "/guide/7"),
            ("./about", "/about"),
            ("../x", "/x"),
            ("./about?tab=b#help", "/about?tab=b#help"),
            ("a/..//other.invalid", "/.//other.invalid"),
            ("\u{00a0}#help", "/%C2%A0#help"),
            ("\u{00a0}//guide/7", "/%C2%A0//guide/7"),
            (" /./about ", " /./about "),
            (" #help ", " #help "),
            (" ?tab=b ", " ?tab=b "),
            (" ht\ttps://example.invalid ", " ht\ttps://example.invalid "),
            ("/\\docs.example/guide", "/\\docs.example/guide"),
            ("\\\\example.invalid\\guide", "\\\\example.invalid\\guide"),
            ("https:#help", "https:#help"),
            ("http:docs.example/help", "http:docs.example/help"),
        ] {
            assert_eq!(mounted_href(input).as_ref(), expected, "{input:?}");
        }
    }

    #[test]
    fn leaves_app_matches_urls_js() {
        assert!(!leaves_app_for("\u{00a0}//guide/7", None));
        assert!(!leaves_app_for(
            "\u{00a0}https://example.invalid/guide",
            None
        ));
        assert!(leaves_app_for(" //example.invalid/guide", None));
        assert!(leaves_app_for("ht\ttps://example.invalid/guide", None));
        assert!(leaves_app_for("\\\\example.invalid\\guide", None));
        for href in [
            "https:#help",
            "HTTPS:#help",
            "https:/about",
            "https:guide/7",
            "https:?tab=b",
        ] {
            assert!(!leaves_app_for(href, Some("https:")), "{href}");
        }
        assert!(leaves_app_for("HTTP:docs.example/help", Some("https:")));
        assert!(leaves_app_for("HTTP:docs.example/help", None));
        assert!(!leaves_app_for("HTTP:docs.example/help", Some("http:")));
        assert!(leaves_app_for("https:/docs.example/help", Some("http:")));
        assert!(leaves_app_for("https:/docs.example/help", None));
        assert!(!leaves_app_for("https:/docs.example/help", Some("https:")));
        assert!(!leaves_app_for("https:#help", Some("http:")));
        assert!(!leaves_app_for("https:#help", None));
        assert!(!leaves_app_for("http:?tab=b", None));
        assert!(scheme_dependent_href("http:docs.example/help"));
        assert!(scheme_dependent_href("https:/docs.example/help"));
        assert!(!scheme_dependent_href("https:#help"));
        assert!(!scheme_dependent_href("https://example.invalid/"));
        assert!(base_dependent_href("/\\docs.example/guide"));
        assert!(base_dependent_href(" \\\\example.invalid\\guide "));
        assert!(base_dependent_href("\\/docs.example/guide"));
        assert!(!base_dependent_href("//docs.example/guide"));
        assert!(!base_dependent_href("/about"));
        assert_eq!(
            origin_protocol(Some("https://site.invalid")),
            Some("https:")
        );
        assert_eq!(
            origin_protocol(Some("HTTP://127.0.0.1:8080")),
            Some("http:")
        );
        assert_eq!(origin_protocol(None), None);
    }

    #[test]
    fn unusual_and_scheme_dependent_urls_match_browser_admission() {
        assert!(!navigable("http://[a]/invalid"));
        assert!(!navigable_any("http://[a]/invalid"));
        assert!(navigable("http://[::1]/valid"));
        assert!(navigable_for("http:?section=home", Some("http:")));
        assert!(!navigable_for("http:?section=home", Some("https:")));
        assert!(navigable_any("http:?section=home"));
        assert!(scheme_dependent_navigable("http:?section=home"));
        assert!(navigable_for("https:#help", Some("https:")));
        assert!(!navigable_for("https:#help", Some("http:")));
        assert!(scheme_dependent_navigable("https:#help"));
        assert!(!navigable_any("ftp://example.com/"));
        assert!(!scheme_dependent_navigable("ftp://example.com/"));
    }
}
