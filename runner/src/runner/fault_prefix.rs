//! HTTP(S)/WS(S) prefix matching for driver faults (LLP 1103).

use exact_grants::split_canonical_net_url;

fn canonical_net_rest(rest: &str) -> String {
    let path_query = exact_route::web_path_query(rest);
    if rest.contains('#') {
        format!("{path_query}#{}", exact_route::fragment_of(rest))
    } else {
        path_query
    }
}

/// Canonicalize an HTTP(S) URL to match WHATWG `new URL(raw).href` (lowercased
/// scheme/host, default port omitted, dot segments resolved, path/query/fragment encoded).
pub(in crate::runner) fn canonical_http_url(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .trim_matches(|c: char| c <= ' ')
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect();
    let (origin, rest) = split_canonical_net_url(&cleaned)?;
    if !origin.starts_with("http://") && !origin.starts_with("https://") {
        return None;
    }
    Some(format!("{origin}{}", canonical_net_rest(rest)))
}

pub(in crate::runner) fn url_starts_with_prefix(url: &str, prefix: &str) -> bool {
    url.starts_with(prefix) || url_prefix_match_len(url, prefix).is_some()
}

/// Use the canonical spelling for a matching origin and the literal spelling
/// for raw matches such as a prefix ending inside an IPv4 address.
pub(super) fn url_prefix_match_len(url: &str, prefix: &str) -> Option<usize> {
    if let Some((url_origin, url_rest)) = split_canonical_net_url(url) {
        let canonical_rest = canonical_net_rest(url_rest);
        if let Some((prefix_origin, prefix_rest)) = split_canonical_net_url(prefix) {
            if url_origin == prefix_origin && canonical_rest.starts_with(prefix_rest) {
                // JavaScript measures the same strings in UTF-16 code units.
                return Some(prefix_origin.len() + prefix_rest.encode_utf16().count());
            }
        } else if let Some((scheme, _)) = url_origin.split_once("://") {
            if (scheme.len() + 1..=scheme.len() + 3).contains(&prefix.len())
                && url_origin.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
            {
                return Some(prefix.len());
            }
        }
    }
    url.starts_with(prefix)
        .then(|| prefix.encode_utf16().count())
}
