//! Declared font tables and literal uses. @ref LLP 1019 D1.

use super::*;
use exact_plan::StackMemberKind;
use std::path::Component as PathComponent;

impl Lowerer<'_> {
    pub(super) fn declare_fonts(
        &mut self,
        file: &File,
        roots: Roots<'_>,
    ) -> Result<(), LowerError> {
        const GENERICS: &[(&str, u32)] = &[
            ("system-ui", 0),
            ("ui-sans-serif", 1),
            ("sans-serif", 2),
            ("ui-serif", 3),
            ("serif", 4),
            ("ui-monospace", 5),
            ("monospace", 6),
            ("ui-rounded", 7),
        ];
        self.font_stacks.extend(
            GENERICS
                .iter()
                .map(|(name, id)| ((*name).to_string(), StacksId(*id))),
        );
        let (root, real_root) = if file.fonts.is_empty() {
            (None, None)
        } else {
            let Some(root) = roots.assets else {
                return err(
                    "lower-font-path",
                    "a font source is relative to its app directory; compile this source with `compile_path`",
                    file.fonts[0].span,
                );
            };
            let root = root.canonicalize().map_err(|e| LowerError {
                id: "lower-font-unreadable",
                message: format!("font asset root `{}` is unreadable: {e}", root.display()),
                span: file.fonts[0].span,
            })?;
            let real_root = roots.assets_real.and_then(|r| r.canonicalize().ok());
            (Some(root), real_root)
        };
        for font in &file.fonts {
            // `-apple-system` unquoted is the system face, as a generic is.
            if self
                .font_stacks
                .keys()
                .map(String::as_str)
                .chain([StackMemberKind::AppleSystem.name()])
                .any(|name| name.eq_ignore_ascii_case(&font.name))
            {
                return err(
                    "lower-font-duplicate",
                    format!(
                        "font family `{}` is already declared or is a generic family",
                        font.name
                    ),
                    font.span,
                );
            }
            let mut seen = BTreeMap::new();
            let mut faces = Vec::new();
            let mut variable = Vec::new();
            for face in &font.faces {
                if seen.insert((face.weight, face.italic), ()).is_some() {
                    let weight = match face.weight {
                        Some([low, high]) if low == high => format!("weight {low}"),
                        Some([low, high]) => format!("weights {low} {high}"),
                        None => "its file's weights".into(),
                    };
                    return err(
                        "lower-font-face-duplicate",
                        format!(
                            "font `{}` declares {weight}{} twice",
                            font.name,
                            if face.italic { " italic" } else { "" }
                        ),
                        face.span,
                    );
                }
                let source = Path::new(&face.source);
                let extension = source
                    .extension()
                    .and_then(|x| x.to_str())
                    .map(str::to_ascii_lowercase);
                if !matches!(extension.as_deref(), Some("ttf" | "otf" | "woff2")) {
                    return err(
                        "lower-font-format",
                        format!("`{}` is not a TTF, OTF or WOFF2 source", face.source),
                        face.span,
                    );
                }
                if !exact_plan::is_portable_asset_path(&face.source) {
                    return err(
                        "lower-font-path",
                        format!(
                            "font source `{}` must be a portable local relative path",
                            face.source
                        ),
                        face.span,
                    );
                }
                if source.is_absolute()
                    || source.components().any(|c| {
                        matches!(
                            c,
                            PathComponent::ParentDir
                                | PathComponent::RootDir
                                | PathComponent::Prefix(_)
                        )
                    })
                {
                    return err(
                        "lower-font-path",
                        format!(
                            "font source `{}` must stay under the app directory",
                            face.source
                        ),
                        face.span,
                    );
                }
                if !matches!(
                    source.components().next(),
                    Some(PathComponent::Normal(first)) if first == "assets"
                ) {
                    return err(
                        "lower-font-path",
                        format!(
                            "font source `{}` must be under the app's `assets/` directory",
                            face.source
                        ),
                        face.span,
                    );
                }
                let root = root.as_ref().expect("fonts have an asset root");
                let (full, canonical) = crate::icons::resolve_asset_file(
                    root,
                    real_root.as_deref(),
                    source,
                )
                .map_err(|e| match e {
                    crate::icons::AssetFileError::Io(e) => LowerError {
                        id: "lower-font-unreadable",
                        message: format!("font source `{}` is unreadable: {e}", face.source),
                        span: face.span,
                    },
                    crate::icons::AssetFileError::Outside => LowerError {
                        id: "lower-font-unreadable",
                        message: format!(
                            "font source `{}` is unreadable under the app directory",
                            face.source
                        ),
                        span: face.span,
                    },
                })?;
                let bytes = std::fs::read(&canonical).map_err(|e| LowerError {
                    id: "lower-font-unreadable",
                    message: format!("font source `{}` is unreadable: {e}", face.source),
                    span: face.span,
                })?;
                // A file that is not one font is refused here rather than
                // left for a native host to fall back from (LLP 1019 D5).
                let sfnt = exact_woff2::sfnt(&bytes).map_err(|e| LowerError {
                    id: "lower-font-format",
                    message: format!("font source `{}` is refused: {e}", face.source),
                    span: face.span,
                })?;
                // The name says the format, so the plan says what a native
                // binary must decode (`fontFormats`) and the web's preload
                // and served type are true.
                let woff2 = exact_woff2::is_woff2(&bytes);
                if woff2 != (extension.as_deref() == Some("woff2")) {
                    let (is, named) = if woff2 {
                        ("a WOFF2 file", "`.woff2`")
                    } else {
                        ("a TrueType or OpenType font", "`.ttf` or `.otf`")
                    };
                    return err(
                        "lower-font-format",
                        format!(
                            "font source `{}` is refused: it is {is}, so its name must end in {named}",
                            face.source
                        ),
                        face.span,
                    );
                }
                // `@font-face`'s `auto` descriptors are the file's own
                // ranges, a WOFF2 file's those of the font it compresses: a
                // static face is normal width at 400.
                let axes = crate::font_axes::read(&sfnt);
                // (Without metadata, it is recorded as no length any file has, so the
                // write check never trusts its faces: Grok's D1 round 3.)
                if face.weight.is_none() {
                    let m = std::fs::metadata(&canonical).ok();
                    self.font_files.push((
                        full.clone(),
                        canonical.clone(),
                        m.as_ref().map_or(u64::MAX, |m| m.len()),
                        m.and_then(|m| m.modified().ok()),
                    ));
                }
                let weight = face.weight.unwrap_or_else(|| {
                    axes.wght.map_or([400, 400], |[low, high]| {
                        [
                            low.round().clamp(1.0, 1000.0) as u16,
                            high.round().clamp(1.0, 1000.0) as u16,
                        ]
                    })
                });
                let stretch = axes.wdth.map_or([1000, 1000], |[low, high]| {
                    let tenths = |p: f32| (p * 10.0).round().clamp(1.0, u16::MAX as f32) as u16;
                    [tenths(low), tenths(high)]
                });
                faces.push(exact_plan::builder::Face {
                    source: face.source.as_str(),
                    weight,
                    stretch,
                    italic: face.italic,
                });
                variable.push(axes.wght.is_some());
            }
            join_pinned_weights(&mut faces, &variable);
            let family = self.b.font_family(&font.name, &faces);
            let stack = self
                .b
                .font_stack(&[(StackMemberKind::Family, Some(family))]);
            self.font_stacks.insert(font.name.clone(), stack);
            self.declared_fonts.insert(
                font.name.clone(),
                DeclaredFont {
                    stack,
                    faces: faces.iter().map(|f| (f.weight[1], f.italic)).collect(),
                },
            );
        }
        Ok(())
    }

    /// The declared families a node's `font-family` can name, for the face
    /// checks ([`font_use`]).
    pub(super) fn font_use(&self, attrs: &[Attr]) -> Result<Vec<FontUse>, LowerError> {
        let uses = font_use(&self.declared_fonts, attrs)?;
        debug_assert!(uses
            .iter()
            .all(|u| self
                .declared_fonts
                .iter()
                .any(|(name, f)| f.stack == u.font.stack
                    && self.font_stacks.get(name) == Some(&f.stack))));
        Ok(uses)
    }

    /// `font-family`'s value with each family name replaced by its stack id,
    /// resolved now. A runtime expression stays a string for the host to
    /// resolve (LLP 1019 D2, 2026-10-11).
    pub(super) fn family_stacks(&mut self, value: &Expr) -> Result<Expr, LowerError> {
        if matches!(value, Expr::Str(s, _) if family_clear(s)) {
            return Ok(value.clone());
        }
        let mut folded = value.clone();
        fold_constant_families(&mut folded, true);
        let mut bundled = None;
        family_arms(&folded, &mut |name, span| {
            if self
                .declared_fonts
                .keys()
                .any(|declared| declared.eq_ignore_ascii_case(name))
            {
                bundled = Some(span);
            }
        })?;
        // Admission folds shared literals; emission keeps the baseline folds
        // and classification for runtime expressions (LLP 1172.013 step 4).
        let mut emission = value.clone();
        fold_constant_families(&mut emission, false);
        let stacks = if Self::literal_arms(&emission) {
            emission
        } else if matches!(emission, Expr::Typed(..)) && Self::literal_family_arms(&folded) {
            folded
        } else {
            let Some(span) = bundled else {
                return Ok(emission);
            };
            if !Self::literal_family_arms(&folded) {
                return err(
                    "lower-font-runtime-bundled",
                    "a runtime `font-family` string may name installed or generic families only; use a literal choice for a bundled font",
                    span,
                );
            }
            folded
        };
        self.replace_arms(stacks, 0, &mut Vec::new())
    }

    /// Refuses a runtime family of an enum type that can name a declared
    /// font: like a string state's, its value reaches the host unresolved and
    /// would be looked up as an installed family, but here the compiler knows
    /// the names.
    pub(super) fn enum_family_bundled(&self, ty: &Ty, span: Span) -> Result<(), LowerError> {
        let e = match ty {
            Ty::Option(inner) => &**inner,
            ty => ty,
        };
        let Ty::Enum(e) = e else {
            return Ok(());
        };
        let mut bundled = false;
        for value in &e.values {
            family_arms(&Expr::Str(value.clone(), span), &mut |name, _| {
                bundled |= self
                    .declared_fonts
                    .keys()
                    .any(|declared| declared.eq_ignore_ascii_case(name));
            })?;
        }
        if bundled {
            return err(
                "lower-font-runtime-bundled",
                "a runtime `font-family` string may name installed or generic families only; use a literal choice for a bundled font",
                span,
            );
        }
        Ok(())
    }

    pub(super) fn literal_arms(e: &Expr) -> bool {
        match e {
            Expr::Str(..) => true,
            Expr::Ternary(_, yes, no, _) => Self::literal_arms(yes) && Self::literal_arms(no),
            Expr::Match { some, none, .. } => Self::literal_arms(some) && Self::literal_arms(none),
            Expr::Let { body, .. } => Self::literal_arms(body),
            _ => false,
        }
    }

    pub(super) fn literal_family_arms(e: &Expr) -> bool {
        let mut folded = e.clone();
        fold_constant_families(&mut folded, true);
        let mut leaves = contract_checking::value_leaves(&folded);
        leaves.all(|leaf| matches!(leaf, Expr::Str(..)))
    }

    /// A literal family's stack, declared as `font-family`'s are: `e`, a
    /// string, becomes the stack's number (stage 6 C's type and family
    /// tokens).
    pub(super) fn replace_family(&mut self, e: &mut Expr) -> Result<(), LowerError> {
        *e = self.replace_arms(e.clone(), 0, &mut Vec::new())?;
        Ok(())
    }

    /// `e`'s literal families replaced by their stacks once `unwrap` `some`
    /// wrappers are taken off: an option match's binding names its
    /// subject's payload, which [`contract_checking::value_leaves`] resolved
    /// through ascriptions, `some` and names before `e` came here.
    fn replace_arms(
        &mut self,
        e: Expr,
        unwrap: usize,
        locals: &mut Vec<FamilyLocal>,
    ) -> Result<Expr, LowerError> {
        Ok(match e {
            // The original family passed its ascription before stack lowering.
            Expr::Typed(value, ..) => self.replace_arms(*value, unwrap, locals)?,
            Expr::Ident(name, span) => {
                let index = locals
                    .iter()
                    .rposition(|local| local.name == name)
                    .expect("literal family result resolves to a let or a some match");
                let local = &mut locals[index];
                // A binding's type fixes how many `some` wrap its family.
                debug_assert!(local.unwrap.is_none_or(|u| u == unwrap));
                local.unwrap = Some(unwrap);
                Expr::Ident(stack_local(&name, index), span)
            }
            Expr::Some(payload, _) if unwrap > 0 => {
                self.replace_arms(*payload, unwrap - 1, locals)?
            }
            _ if unwrap > 0 => unreachable!("a resolved some subject has only these"),
            // A clear stays a string so the runner retains its written bit.
            Expr::Str(ref name, _) if name.trim().is_empty() || family_clear(name) => e,
            Expr::Str(name, span) => {
                // A quoted comma belongs to one family, not a cached list.
                let cache_key = format!("\0{name}");
                let stack = if let Some(stack) = self.font_stacks.get(&cache_key) {
                    *stack
                } else {
                    let names = family_names(&name, span)?;
                    let mut members = Vec::new();
                    let mut single_stack = None;
                    for name in names {
                        let single = if let Some((_, stack)) = self
                            .font_stacks
                            .iter()
                            .find(|(key, _)| key.eq_ignore_ascii_case(&name))
                        {
                            *stack
                        } else {
                            // Unquoted, `-apple-system` is its own member kind
                            // (`family_names` keeps a quoted one's quotes).
                            let member = if name == StackMemberKind::AppleSystem.name() {
                                (StackMemberKind::AppleSystem, None)
                            } else {
                                let family = self.b.font_family(name.trim_matches('"'), &[]);
                                (StackMemberKind::Family, Some(family))
                            };
                            let stack = self.b.font_stack(&[member]);
                            self.font_stacks.insert(name, stack);
                            stack
                        };
                        single_stack = Some(single);
                        let plan = self.b.plan();
                        let member =
                            plan.stack_member(plan.stack(single).members.iter().next().unwrap());
                        members.push((member.kind, member.family));
                    }
                    let stack = if members.len() == 1 {
                        single_stack.unwrap()
                    } else {
                        self.b.font_stack(&members)
                    };
                    self.font_stacks.insert(cache_key, stack);
                    stack
                };
                Expr::Number(stack.0 as f64, span)
            }
            Expr::Ternary(cond, yes, no, span) => Expr::Ternary(
                cond,
                Box::new(self.replace_arms(*yes, 0, locals)?),
                Box::new(self.replace_arms(*no, 0, locals)?),
                span,
            ),
            Expr::Match {
                subject,
                var,
                some,
                none,
                span,
            } => {
                let index = locals.len();
                locals.push(FamilyLocal::new(&var));
                let some = self.replace_arms(*some, 0, locals)?;
                let local = locals.pop().unwrap();
                debug_assert_eq!(locals.len(), index);
                let none = self.replace_arms(*none, 0, locals)?;
                // The payload's stack, read in the subject's scope.
                let stack = match local.unwrap {
                    Some(unwrap) => {
                        Some(self.replace_arms((*subject).clone(), unwrap + 1, locals)?)
                    }
                    None => None,
                };
                let matched = Expr::Match {
                    subject,
                    var: var.clone(),
                    some: Box::new(some),
                    none: Box::new(none),
                    span,
                };
                with_stack_local(matched, &var, index, stack, span)
            }
            Expr::Let {
                name,
                value,
                body,
                span,
            } => {
                let index = locals.len();
                locals.push(FamilyLocal::new(&name));
                let body = self.replace_arms(*body, 0, locals)?;
                let local = locals.pop().unwrap();
                debug_assert_eq!(locals.len(), index);
                let stack = match local.unwrap {
                    Some(unwrap) => Some(self.replace_arms((*value).clone(), unwrap, locals)?),
                    None => None,
                };
                let body = Expr::Let {
                    name: name.clone(),
                    value,
                    body: Box::new(body),
                    span,
                };
                with_stack_local(body, &name, index, stack, span)
            }
            _ => unreachable!("family_arms admitted only these"),
        })
    }
}

/// A `let` or option match binding in scope while [`Lowerer::replace_arms`]
/// rewrites a family, and, once a result reads it, how many `some` its
/// stack-valued local unwraps from the binding's value.
struct FamilyLocal {
    name: String,
    unwrap: Option<usize>,
}

impl FamilyLocal {
    fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            unwrap: None,
        }
    }
}

/// The name of the stack-valued local beside binding `name`, `index` deep.
/// The depth keeps a match's local, which also wraps the `none` arm, from
/// capturing a same-named outer binding's there.
fn stack_local(name: &str, index: usize) -> String {
    format!("{name}@font-stack{index}")
}

/// `body` under binding `name`'s stack-valued local, when a result read
/// it. The string binding still serves conditions and subjects.
fn with_stack_local(body: Expr, name: &str, index: usize, stack: Option<Expr>, span: Span) -> Expr {
    match stack {
        Some(value) => Expr::Let {
            name: stack_local(name, index),
            value: Box::new(value),
            body: Box::new(body),
            span,
        },
        None => body,
    }
}

/// The families of `declared` a node's `font-family` (in `attrs`, its
/// rows as lowered) can name, for the face checks: one for a literal, one
/// per declared arm for a choice, each tuple's for a token. The design
/// server's write check calls this too (`theme::rows`).
pub(crate) fn font_use(
    declared: &BTreeMap<String, DeclaredFont>,
    attrs: &[Attr],
) -> Result<Vec<FontUse>, LowerError> {
    let Some(family) = attrs.iter().find(|a| a.name == "font-family") else {
        return Ok(Vec::new());
    };
    let mut names = Vec::new();
    // A family token's name is no family (stage 6 C): the families of
    // its stack, each tuple's, are what the node uses.
    let mut leaves = Vec::new();
    crate::theme::leaves(&family.value, &mut Vec::new(), &mut leaves);
    let tokens: Vec<Vec<String>> = leaves
        .iter()
        .filter_map(|e| match e {
            Expr::Str(text, _) => crate::theme::measure_values(text).map(|(_, v)| v),
            _ => None,
        })
        .collect();
    if tokens.is_empty() {
        let mut folded = family.value.clone();
        fold_constant_families(&mut folded, true);
        family_arms(&folded, &mut |name, _| names.push(name.to_string()))?;
    }
    for stack in tokens.iter().flatten() {
        let members = exact_kernel::style::theme::typeface::family_members(stack);
        names.extend(members.into_iter().filter(|(f, _)| *f).map(|(_, m)| m));
    }
    let italic = match attrs.iter().find(|a| a.name == "font-style") {
        None => Some(false),
        Some(a) => match &a.value {
            Expr::Str(s, _) if s == "normal" => Some(false),
            Expr::Str(s, _) if s == "italic" => Some(true),
            Expr::Str(..) => Some(false), // the kernel parser names the invalid value
            _ => None,
        },
    };
    let mut uses = Vec::new();
    for name in names {
        if let Some((_, font)) = declared
            .iter()
            .find(|(declared, _)| declared.eq_ignore_ascii_case(&name))
        {
            uses.push(FontUse {
                font: font.clone(),
                italic,
            });
        }
    }
    Ok(uses)
}

/// `font-family="inherit"` (or `unset`), as a reset writes it: a written
/// clear, which names no family and passes a control's start (LLP 1104 D4).
fn family_clear(s: &str) -> bool {
    ["inherit", "unset"].contains(&s.trim().to_ascii_lowercase().as_str())
}

/// Visit the literal family names for validation, including ones beside
/// runtime arms; the remaining string is resolved when it changes.
fn family_arms(e: &Expr, visit: &mut dyn FnMut(&str, Span)) -> Result<(), LowerError> {
    for leaf in contract_checking::value_leaves(e) {
        if let Expr::Str(name, span) = leaf {
            if name.trim().is_empty() || family_clear(name) {
                continue;
            }
            for member in family_names(name, *span)? {
                visit(&member, *span);
            }
        }
    }
    Ok(())
}

pub(super) fn literal_template(value: &Expr) -> bool {
    matches!(value, Expr::Template(parts, _) if parts.iter().all(|part| matches!(part,
        contract_syntax::TemplatePart::Text(_) | contract_syntax::TemplatePart::Expr(Expr::Str(..)))))
}

fn fold_constant_families(value: &mut Expr, normalized: bool) {
    let literal = literal_template(value);
    match value {
        Expr::Template(parts, span) if literal => {
            let text = parts
                .iter()
                .map(|part| match part {
                    contract_syntax::TemplatePart::Text(text)
                    | contract_syntax::TemplatePart::Expr(Expr::Str(text, _)) => text.as_str(),
                    _ => unreachable!(),
                })
                .collect::<String>();
            *value = Expr::Str(text, *span);
        }
        Expr::Ternary(_, yes, no, _) => {
            fold_constant_families(yes, normalized);
            fold_constant_families(no, normalized);
        }
        Expr::Match {
            subject,
            some,
            none,
            ..
        } => {
            // A `some` subject's payload is the binding's family.
            if normalized {
                fold_constant_families(subject, normalized);
            }
            fold_constant_families(some, normalized);
            fold_constant_families(none, normalized);
        }
        Expr::Some(payload, _) if normalized => fold_constant_families(payload, normalized),
        Expr::Let { value, body, .. } => {
            if normalized {
                fold_constant_families(value, normalized);
            }
            fold_constant_families(body, normalized);
        }
        Expr::Typed(value, ..) if normalized => fold_constant_families(value, normalized),
        _ => {}
    }
}

fn family_names(value: &str, span: Span) -> Result<Vec<String>, LowerError> {
    exact_forma::family_names(value).map_err(|e| LowerError {
        id: e.id,
        message: e.message,
        span,
    })
}

/// Several pinned weights of one variable file become one face over their
/// span, so the web declares one `@font-face` and fetches the file once.
/// Every host draws a request inside a range at its own `wght` (LLP 1019
/// D2), so a weight between two of them is drawn as asked rather than at
/// the nearer one; the declared weights draw as before. A span another face
/// of the same style overlaps stays apart, since matching would then choose
/// between them.
fn join_pinned_weights(faces: &mut Vec<exact_plan::builder::Face<'_>>, variable: &[bool]) {
    let pinned =
        |i: usize, f: &exact_plan::builder::Face<'_>| variable[i] && f.weight[0] == f.weight[1];
    let mut keep = vec![true; faces.len()];
    for i in 0..faces.len() {
        if !keep[i] || !pinned(i, &faces[i]) {
            continue;
        }
        let group: Vec<usize> = (i..faces.len())
            .filter(|&j| {
                keep[j]
                    && pinned(j, &faces[j])
                    && faces[j].source == faces[i].source
                    && faces[j].italic == faces[i].italic
            })
            .collect();
        if group.len() < 2 {
            continue;
        }
        let low = group.iter().map(|&j| faces[j].weight[0]).min().unwrap();
        let high = group.iter().map(|&j| faces[j].weight[1]).max().unwrap();
        let overlapped = (0..faces.len()).any(|k| {
            !group.contains(&k)
                && keep[k]
                && faces[k].italic == faces[i].italic
                && faces[k].weight[0] <= high
                && faces[k].weight[1] >= low
        });
        if overlapped {
            continue;
        }
        faces[i].weight = [low, high];
        for &j in &group[1..] {
            keep[j] = false;
        }
    }
    let mut keep = keep.into_iter();
    faces.retain(|_| keep.next().unwrap());
}
