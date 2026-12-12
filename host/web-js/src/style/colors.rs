//! Bound colour maps for the JS target: system colour roles, design theme
//! tokens (including unclamped mix operands for out-of-range relative colours),
//! and plan-gated `-exact-platform-color()` literals (LLP 1095 D2–D4, D10).

use super::bound::invalid_unset;
use exact_plan::Plan;

/// A bound value naming a colour role (LLP 1095 D2) as the role's CSS: each
/// whole ident token that is a role's name or its WebKit `-apple-system-*`
/// alias, so a role inside a gradient, a shadow or a shorthand is one too;
/// the kernel's table, so literal and bound values agree. A `url()`, a
/// string, a comment, a hash and a function's name are tokens of their own,
/// and an ident is matched whole, so `context-fill`, `--exact-label` and
/// `url(label.png)` stay as written.
pub static SYSTEM_COLOR_MAP: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    use exact_kernel::{ColorValue, COLOR_ROLES};
    // `main` sets the web's column before it emits; a test process does here,
    // so the map does not depend on which test builds it first.
    #[cfg(test)]
    exact_kernel::style::roles::set_column(exact_kernel::style::roles::Column::Neutral);
    let mut pairs = Vec::new();
    for (i, r) in COLOR_ROLES.iter().enumerate() {
        let mut css = String::new();
        exact_kernel::gradient::color_css(&mut css, ColorValue::Role(i as u8));
        // A CSS colour by its name; an Exact role as `-exact-<role>` (LLP
        // 1081 D2), so a bare role name stays as written and is no colour.
        let name = if exact_kernel::style::roles::is_css_system(r) {
            r.name.to_ascii_lowercase()
        } else {
            format!("-exact-{}", r.name)
        };
        pairs.push(format!("{name:?}:{css:?}"));
        if !r.alias.is_empty() {
            pairs.push(format!("{:?}:{css:?}", r.alias));
        }
    }
    format!(
        r#"(M=>v=>typeof v==="string"?v.replace(/url\(\s*(?:"[^"]*"|'[^']*'|[^)]*)\)|"[^"]*"|'[^']*'|\/\*[\s\S]*?\*\/|#[-\w]*|[-\w\\\u0080-\uffff]+\(?/gi,t=>M[t.toLowerCase()]??t):v)({{{}}})"#,
        pairs.join(",")
    )
});

/// [`SYSTEM_COLOR_MAP`] for a binding of `plan`, gated as the runner's
/// `set_plan_style` is (LLP 1095 D3): a value with a `-exact-platform-color()` is
/// admitted only as one of the plan's own string literals, and writes what
/// the literal path writes for each of its functions; any other is refused
/// (an invalid computed declaration: CSS unset, with a diagnostic). A site
/// that says a refusal in its own words passes a function as the second
/// argument, which the map returns the result of instead (`shape.js`'s faces).
pub fn color_map(plan: &Plan) -> String {
    let map = platform_map(plan);
    match theme_map(plan) {
        Some(theme) => format!("((T,M)=>(v,r)=>M(T(v),r))({theme},{map})"),
        None => map,
    }
}

/// @ref LLP 1095 D4 — a bound colour that names a theme entry, or a role the
/// theme overrides, writes what the literal path writes for the entry: the
/// kernel's CSS for the colour it stands for. `None` without a theme.
fn theme_map(plan: &Plan) -> Option<String> {
    if plan.theme.is_empty() {
        return None;
    }
    let _theme = exact_kernel::style::theme::bind(&exact_runner::bridge::theme_table(plan));
    let _profiles = exact_kernel::style::profiled::declarations(
        plan.profiles
            .iter()
            .map(|row| (plan.str(row.name), plan.str(row.src), plan.str(row.intent))),
    );
    let [mut names, mut written, mut mix_names, mut roles, mut written_roles, mut mix_roles] =
        [(); 6].map(|()| Vec::new());
    let varying = crate::modes::properties(plan);
    let mix_varying = crate::modes::mix_properties(plan, &varying);
    for row in &plan.theme {
        let value = plan.str(row.value);
        let Some(colour) = exact_kernel::ColorValue::parse_light_dark(value)
            .or_else(|| exact_kernel::Color::parse(value).map(exact_kernel::ColorValue::Fixed))
        else {
            continue;
        };
        let role = plan.str(row.role);
        // The tint's roles stay themselves (`ColorValue::themed`): the page's
        // `--exact-accent` carries the theme's colour under an authored one.
        if exact_kernel::style::roles::role(role).is_some_and(exact_kernel::style::roles::tint) {
            continue;
        }
        let mut css = String::new();
        exact_kernel::gradient::color_css(&mut css, colour);
        let name = plan.str(row.name);
        // A token that varies by an app axis is its property (LLP 1121 D7).
        let varies = varying.iter().find(|(n, _)| n == name);
        let mix_var = mix_varying.iter().find(|(n, _)| n == name);
        let text = match varies {
            Some((_, prop)) => {
                css = format!("var({prop})");
                None
            }
            None => crate::modes::written_colour(value, colour),
        };
        let mix_text = match (varies, mix_var) {
            (_, Some((_, mix_prop))) => Some(format!("var({mix_prop})")),
            (Some(_), None) => None,
            (None, None) => crate::modes::unclamped_mix_css(value),
        };
        let json = |s: &str| serde_json::to_string(s).unwrap();
        let entry = |key: String,
                     to: &mut Vec<String>,
                     written: &mut Vec<String>,
                     mix: &mut Vec<String>| {
            to.push(format!("{key}:{}", json(&css)));
            written.extend(text.map(|t| format!("{key}:{}", json(t))));
            mix.extend(mix_text.as_deref().map(|t| format!("{key}:{}", json(t))));
        };
        entry(json(name), &mut names, &mut written, &mut mix_names);
        if !role.is_empty() {
            entry(
                json(&role.to_ascii_lowercase()),
                &mut roles,
                &mut written_roles,
                &mut mix_roles,
            );
        }
    }
    // A name is read where the kernel reads one, as it reads it: a shadow's or
    // ordinary row's colour as its bytes (`N`, a role `R`); a gradient's stop as
    // the text the plan carries (`X`, a role's override `Y`), so the browser
    // interpolates a stop as the kernel does; and a `color-mix()`'s operand
    // after its `in <space>` as the unclamped colour (`U`, a role's override
    // `V`, inheriting `X`/`Y`), carrying `color(srgb-linear …)` or its
    // companion property when a relative colour exceeds CSS's parse clamp, so
    // the browser mixes what the build's fold and the native runner read (LLP
    // 1095 D10). A role drawn in the tint is in no map, as it is in no kernel
    // table: its row keeps the role. A `light-dark()` half names nothing (D1),
    // but a mix in one is read; any other colour function is copied whole, and
    // so is one that is a synthetic token's text, which is its name (LLP 1121
    // D3), as are a comment, a `url()` and a quoted string. `E` finds the end
    // of a function or a mix's method by CSS's tokens: a parenthesis or a comma
    // in a comment or a string is neither.
    Some(format!(
        r#"((N,X,U,R,Y,V,H)=>{{X=Object.assign({{}},N,X);Y=Object.assign({{}},R,Y);U=Object.assign({{}},X,U);V=Object.assign({{}},Y,V);const F=/\/\*[\s\S]*?\*\/|url\(\s*(?:"(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'|[^)]*)\)|"(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'|(?<![-\w])(?:light-dark|color-mix|rgba?|hsla?|hwb|lab|lch|oklab|oklch|color|-exact-platform-color|(?:repeating-)?(?:linear|radial|conic)-gradient)\(/gi,T=/url\(\s*(?:"[^"]*"|'[^']*'|[^)]*)\)|"[^"]*"|'[^']*'|\/\*[\s\S]*?\*\/|#[-\w]*|[-\w.\\\u0080-\uffff]+\(?/gi,M=(s,D,Q)=>s.replace(T,t=>Object.hasOwn(D,t)?H(D[t]):Object.hasOwn(Q,t.toLowerCase())?H(Q[t.toLowerCase()]):t),E=(v,j,c)=>{{let d=0;while(j<v.length){{const x=v[j++];if(x==="\\")j++;else if(x==="/"&&v[j]==="*"){{const e=v.indexOf("*/",j+1);if(e<0)return -1;j=e+2}}else if(x==='"'||x==="'"){{while(j<v.length&&v[j]!==x)j+=v[j]==="\\"?2:1;j++}}else if(x==="(")d++;else if(d&&x===")")d--;else if(!d&&x===c)return j}}return -1}},S=(v,k)=>{{let o="",at=0,m;const W=k===2?s=>s:k===1?s=>M(s,U,V):k?s=>M(s,X,Y):s=>M(s,N,R),D=k===1?U:k===3?X:N;if(k===1&&/^(?:\s|\/\*[\s\S]*?\*\/)*in(?:\s|\/\*)/i.test(v)){{at=E(v,0,",");if(at<0)return v;o=v.slice(0,at)}}F.lastIndex=at;while((m=F.exec(v))){{if(m[0].slice(-1)!=="("){{o+=W(v.slice(at,m.index))+m[0];at=F.lastIndex;continue}}let j=E(v,F.lastIndex,")");const open=j<0;if(open)j=v.length;const f=v.slice(m.index,j),n=F.lastIndex-m.index,x=open?-1:/gradient\($/i.test(m[0])?2:["color-mix(","light-dark("].indexOf(m[0].toLowerCase());o+=W(v.slice(at,m.index))+(Object.hasOwn(D,f)?H(D[f]):x<0?f:f.slice(0,n)+S(f.slice(n,-1),x+1)+")");at=j;F.lastIndex=j}}return o+W(v.slice(at))}};return v=>typeof v!=="string"?v:S(v,0)}})({{{}}},{{{}}},{{{}}},{{{}}},{{{}}},{{{}}},{})"#,
        names.join(","),
        written.join(","),
        mix_names.join(","),
        roles.join(","),
        written_roles.join(","),
        mix_roles.join(","),
        // Whether a row read a token, which a mode boundary asks (modes.js).
        match crate::modes::runtime(plan) {
            true => "v=>((globalThis.exact??={}).$th=1,v)",
            false => "v=>v",
        }
    ))
}

/// [`SYSTEM_COLOR_MAP`] behind the platform-colour gate.
fn platform_map(plan: &Plan) -> String {
    let admitted: Vec<String> = plan
        .strings
        .iter()
        .filter(|s| s.contains(PLATFORM))
        .map(|s| {
            format!(
                "{}:{}",
                serde_json::to_string(s).unwrap(),
                serde_json::to_string(&platform_css(s)).unwrap()
            )
        })
        .collect();
    if admitted.is_empty() {
        return SYSTEM_COLOR_MAP.clone();
    }
    format!(
        "((P,M)=>(v,r)=>typeof v===\"string\"&&v.includes(\"{PLATFORM}\")?Object.hasOwn(P,v)?M(P[v]):typeof r===\"function\"?r(v):{refused}:M(v))({{{}}},{m})",
        admitted.join(","),
        m = SYSTEM_COLOR_MAP.as_str(),
        refused = invalid_unset("color")
    )
}

const PLATFORM: &str = "-exact-platform-color(";

/// `text` with each `-exact-platform-color()` in it as its CSS (its `web` colour or
/// its fallback), as the kernel writes a literal's.
fn platform_css(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(PLATFORM) {
        out.push_str(&rest[..at]);
        let call = &rest[at..];
        let mut depth = 0usize;
        let end = call
            .char_indices()
            .find_map(|(i, c)| {
                match c {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            return Some(i + 1);
                        }
                    }
                    _ => {}
                }
                None
            })
            .unwrap_or(call.len());
        match exact_kernel::ColorValue::parse_light_dark(&call[..end]) {
            Some(c) => exact_kernel::gradient::color_css(&mut out, c),
            None => out.push_str(&call[..end]),
        }
        rest = &call[end..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::color_map;
    use crate::style::tests::run;

    #[test]
    fn a_literal_synthetic_color_mix_over_a_varying_token_emits_tuple_rules() {
        let dir = crate::TestDir::new("exact-web-js-synthetic-mode");
        std::fs::write(
            dir.join("app.forma"),
            "forma t\n\naxes\n  dark-style = black | dim  under scheme=dark\n\ntheme\n  surface = light-dark(#ffffff, #1c1c1e)\n    when dark-style=dim: light-dark(#ffffff, #2c2c2e)\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("app.contract"),
            "component App\n  view\n    column\n      box background-color=\"color-mix(in srgb, #5a6a6f 9%, surface)\"\n",
        )
        .unwrap();
        let plan = contract::compile_path(&dir.join("app.contract")).unwrap();
        let out = crate::emit::emit(&plan, false, false).unwrap();
        assert!(
            out.css.contains("background-color:var(--x-s1);"),
            "{}",
            out.css
        );
        assert!(out.css.contains("0.1316862745098039"), "{}", out.css);
        assert!(out.css.contains("0.18878431372549018"), "{}", out.css);
    }

    #[test]
    fn an_out_of_range_relative_color_token_is_unclamped_in_color_mix_only() {
        let dir = crate::TestDir::new("exact-web-js-unclamped-mix");
        std::fs::write(
            dir.join("app.forma"),
            "forma t\n\ntheme\n  bright = oklab(from white 1.4 0 0)\n  pair = light-dark(oklab(from white 1.4 0 0), hsl(120 0% 100%))\n  CanvasText = oklab(from white 1.4 0 0)\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("app.contract"),
            "component App\n  state c: string = \"bright\"\n  view\n    column\n      box background-color=c\n",
        )
        .unwrap();
        let plan = contract::compile_path(&dir.join("app.contract")).unwrap();
        let linear = exact_color::Wide::new(
            exact_color::Space::SrgbLinear,
            match exact_color::parse_unclamped("oklab(1.4 0 0)").unwrap() {
                exact_color::Parsed::Wide(w) => w.linear_srgb(),
                _ => unreachable!(),
            },
            1.0,
        )
        .css();
        let values = [
            "bright",
            "linear-gradient(in oklab, bright, black)",
            "color-mix(in oklab, bright, black)",
            "color-mix(in oklab, pair, black)",
            "color-mix(in oklab, CanvasText, black)",
            "linear-gradient(in oklab, color-mix(in oklab, bright, black), bright)",
            "light-dark(color-mix(in oklab, bright, black), black)",
        ];
        assert_eq!(
            run(&color_map(&plan), &values),
            serde_json::json!([
                "oklab(1 0 0)",
                "linear-gradient(in oklab, oklab(1 0 0), black)",
                format!("color-mix(in oklab, {linear}, black)"),
                format!("color-mix(in oklab, light-dark({linear}, hsl(120 0% 100%)), black)"),
                format!("color-mix(in oklab, {linear}, black)"),
                format!(
                    "linear-gradient(in oklab, color-mix(in oklab, {linear}, black), oklab(1 0 0))"
                ),
                format!("light-dark(color-mix(in oklab, {linear}, black), black)"),
            ])
        );
    }

    #[test]
    fn a_varying_out_of_range_token_gets_a_companion_mix_property() {
        let dir = crate::TestDir::new("exact-web-js-unclamped-varying");
        std::fs::write(
            dir.join("app.forma"),
            "forma t\n\naxes\n  palette = paper | night\n\ntheme\n  bright = oklab(from white 1.4 0 0)\n    when palette=night: #222222\n    when contrast=more: oklab(from white 1.6 0 0)\n    when palette=night contrast=more: #111111\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("app.contract"),
            "component App\n  state c: string = \"bright\"\n  view\n    column\n      box background-color=\"bright\"\n      box background-color=c\n",
        )
        .unwrap();
        let plan = contract::compile_path(&dir.join("app.contract")).unwrap();
        let out = crate::emit::emit(&plan, false, false).unwrap();
        let linear_of = |raw: &str| {
            exact_color::Wide::new(
                exact_color::Space::SrgbLinear,
                match exact_color::parse_unclamped(raw).unwrap() {
                    exact_color::Parsed::Wide(w) => w.linear_srgb(),
                    _ => unreachable!(),
                },
                1.0,
            )
            .css()
        };
        let l14 = linear_of("oklab(1.4 0 0)");
        let l16 = linear_of("oklab(1.6 0 0)");
        assert!(out.css.contains("--x-bright:oklab(1 0 0);"), "{}", out.css);
        assert!(
            out.css.contains(&format!("--xm-bright:{l14};")),
            "{}",
            out.css
        );
        assert!(
            out.css.contains("--x-bright:#222222ff;") && out.css.contains("--xm-bright:#222222ff;"),
            "{}",
            out.css
        );
        assert!(
            out.css.contains("@media (prefers-contrast: more)")
                && out.css.contains(&format!("--xm-bright:{l16};")),
            "{}",
            out.css
        );
        assert!(out.js.contains("\"--xm-bright\":\"bright\""), "{}", out.js);
        let values = [
            "bright",
            "linear-gradient(in oklab, bright, black)",
            "color-mix(in oklab, bright, black)",
        ];
        assert_eq!(
            run(&color_map(&plan), &values),
            serde_json::json!([
                "var(--x-bright)",
                "linear-gradient(in oklab, var(--x-bright), black)",
                "color-mix(in oklab, var(--xm-bright), black)",
            ])
        );
        let _dev = crate::modes::every_for(&plan, true);
        let design = crate::modes::design(&plan);
        let row = design["tokens"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "bright")
            .unwrap();
        assert_eq!(row["prop"], "--x-bright");
        assert_eq!(row["mixProp"], "--xm-bright");
        let mix_css = row["mixCss"].as_array().unwrap();
        assert_eq!(
            mix_css,
            &vec![
                serde_json::Value::String(l14),
                serde_json::Value::String(l16),
                serde_json::Value::String("#222222ff".into()),
                serde_json::Value::String("#111111ff".into()),
            ]
        );
        assert!(
            design["structure"]
                .as_str()
                .unwrap()
                .contains("mix:--xm-bright"),
            "{design}"
        );
    }
}
