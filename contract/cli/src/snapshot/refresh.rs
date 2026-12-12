//! The refresh uses the data seam's source types, without a render resource.
use super::{compile_entries, Entry};
use crate::{BakeError, DataSource, Manifest};
use exact_plan::{builder::PlanBuilder, Plan, TypeKind, TypesId, Value};
use exact_runner::{Answer, DataError, Store};
use std::{borrow::Cow, collections::BTreeMap, path::Path};

/// Compile the entries once, for declarations, validation and the bundle receipt.
pub fn entries(app: &Path) -> Result<BTreeMap<String, Entry>, String> {
    compile_entries(app, &Manifest::read(app)?).map_err(|errors| {
        errors
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    })
}

/// Check immediate refresh answers; pending and unavailable answers are checked
/// by their source declarations. No host executes requests during this check.
/// Epoch zero is the bake's unknown date, as on the app's data seam, and a
/// configured widget's refresh is asked with its defaults.
pub fn check_refreshes(
    entries: &BTreeMap<String, Entry>,
    data: &mut impl DataSource,
) -> Result<(), String> {
    for (kind, entry) in entries {
        let plan = &entry.plan;
        let Some(refresh) = plan.snapshot_refresh else {
            continue;
        };
        let signature = plan.source(refresh);
        let name = plan.str(signature.name);
        data.bind(plan);
        let mut store = Store::new(data.grants(), []);
        let args = exact_runner::entry::refresh_args(plan, 0.0, None)
            .map_err(|e| format!("widget {kind}: refresh `{name}`: {e}"))?;
        match data.answer(&mut store, name, &args) {
            Ok(Answer::Now(value)) => {
                if let Some(mismatch) = mismatch(plan, signature.ty, &value, "result") {
                    return Err(format!("widget {kind}: refresh `{name}` {mismatch}; repair the data module to match its declared source signature"));
                }
            }
            Err(DataError::UnknownSource(_)) => {
                return Err(format!(
                "widget {kind}: unknown refresh `{name}`; implement the declared refresh source"
            ))
            }
            Ok(Answer::Later(request)) => {
                if let Some(token) = request.continuation {
                    data.discard(token);
                }
            }
            // A refresh that fails at bake fails on the device too: nothing
            // declares a bad argument, a broken seam or a thrown failure away.
            Err(
                DataError::BadArguments(why)
                | DataError::Interface(why)
                | DataError::Failed(_, why, _),
            ) => {
                return Err(format!(
                    "widget {kind}: refresh `{name}` failed at bake: {why}; repair the data module"
                ));
            }
            // An async source or a Rust source seeded away in the dev producer
            // is checked by the emitted Sources signature, not a fake response.
            // A Rust source's own error is also `Unavailable`; the device sees it.
            Err(_) => {}
        }
    }
    Ok(())
}

/// Bake the app with a separate data instance from the refresh check. A refresh
/// can mutate module state without changing the app's compiled resource values.
pub fn bake_app(
    entries: &BTreeMap<String, Entry>,
    plan: Plan,
    data: impl DataSource,
    refresh_data: impl DataSource,
) -> Result<Plan, BakeError> {
    bake_app_with_warnings(entries, plan, data, refresh_data).map(|(plan, _)| plan)
}

/// Bake with an isolated refresh check and retain deferred-call warnings.
pub fn bake_app_with_warnings(
    entries: &BTreeMap<String, Entry>,
    plan: Plan,
    data: impl DataSource,
    mut refresh_data: impl DataSource,
) -> Result<(Plan, Vec<String>), BakeError> {
    check_refreshes(entries, &mut refresh_data).map_err(|message| BakeError::Lint {
        id: "snapshot-refresh",
        message,
        site: None,
    })?;
    drop(refresh_data);
    crate::bake_with_warnings(plan, data)
}

fn mismatch(plan: &Plan, ty: TypesId, value: &Value, at: &str) -> Option<String> {
    if value.conforms(plan, ty) {
        return None;
    }
    let row = plan.type_(ty);
    match (row.kind, value) {
        (TypeKind::List, Value::List(items)) => items
            .iter()
            .enumerate()
            .find_map(|(i, value)| mismatch(plan, row.elem.unwrap(), value, &format!("{at}[{i}]"))),
        (TypeKind::Option, Value::Option(Some(value))) => {
            mismatch(plan, row.elem.unwrap(), value, at)
        }
        (TypeKind::Record, Value::Record(values)) => {
            let fields: Vec<_> = row.fields.iter().map(|id| plan.field(id)).collect();
            if values.len() < fields.len() {
                return Some(format!(
                    "{at} is missing field `{}` (expected {} fields, got {})",
                    plan.str(fields[values.len()].name),
                    fields.len(),
                    values.len()
                ));
            }
            if values.len() > fields.len() {
                return Some(format!(
                    "{at} has {} fields, expected {}",
                    values.len(),
                    fields.len()
                ));
            }
            // Values are positional at the data seam. Diagnose order only if
            // a permutation of these values satisfies every declared field.
            let mut remaining: Vec<_> = values.iter().collect();
            let reordered = fields.iter().all(|f| {
                if let Some(i) = remaining.iter().position(|v| v.conforms(plan, f.ty)) {
                    remaining.remove(i);
                    true
                } else {
                    false
                }
            });
            if reordered {
                return Some(format!(
                    "{at} has the wrong field order; expected {{{}}}",
                    fields
                        .iter()
                        .map(|f| plan.str(f.name))
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
            fields.iter().zip(values.iter()).find_map(|(f, value)| {
                mismatch(plan, f.ty, value, &format!("{at}.{}", plan.str(f.name)))
            })
        }
        _ => Some(format!(
            "{at} expected {:?}, got {}",
            row.kind,
            match value {
                Value::Number(n) if !n.is_finite() => "a non-finite number",
                Value::Number(_) => "number",
                Value::Bool(_) => "bool",
                Value::HeapStr(_) | Value::InlineStr(_) => "string",
                Value::Unit => "unit",
                Value::Option(_) => "option",
                Value::List(_) => "list",
                Value::Record(_) => "record",
            }
        )),
    }
}

/// The combined data contract for tooling such as TypeScript declarations.
/// Only widget refreshes can add sources to the compiled app plan.
pub fn source_plan<'a, T: std::borrow::Borrow<Plan>>(
    entries: &BTreeMap<String, T>,
    plan: &'a Plan,
) -> Result<Cow<'a, Plan>, String> {
    if entries
        .values()
        .all(|e| e.borrow().snapshot_refresh.is_none())
    {
        return Ok(Cow::Borrowed(plan));
    }
    let mut builder = PlanBuilder::from_plan(plan.clone());
    // Each name's signature, and the widget that declared it when no app source did.
    let mut signatures = BTreeMap::new();
    for source in &plan.sources {
        signatures.insert(
            plan.str(source.name).to_string(),
            (signature(plan, source), None),
        );
    }
    for (kind, entry) in entries {
        let from = entry.borrow();
        let Some(refresh) = from.snapshot_refresh else {
            continue;
        };
        let source = from.source(refresh);
        let name = from.str(source.name);
        let wanted = signature(from, source);
        if let Some((existing, widget)) = signatures.get(name) {
            if existing != &wanted {
                return Err(match widget {
                    Some(other) => format!("widgets `{other}` and `{kind}` share refresh `{name}` with different source signatures; a refresh receives its widget's configuration and returns its props, so give both the same `configuration` and props or name a refresh for each"),
                    None => format!("refresh `{name}` and the app declare different source signatures; make their parameters and result agree (a configured widget's refresh takes the date, then its configuration)"),
                });
            }
            continue;
        }
        signatures.insert(name.into(), (wanted, Some(kind)));
        let params: Vec<_> = source
            .params
            .iter()
            .map(|id| copy_type(&mut builder, from, from.source_param(id).ty))
            .collect();
        let result = copy_type(&mut builder, from, source.ty);
        builder.source(name, &params, result);
    }
    builder
        .finish()
        .map(Cow::Owned)
        .map_err(|e| format!("invalid entry source contract: {e}"))
}

fn signature(plan: &Plan, source: &exact_plan::SourcesRow) -> String {
    fn shape(plan: &Plan, id: TypesId) -> String {
        let ty = plan.type_(id);
        let mut fields: Vec<_> = ty
            .fields
            .iter()
            .map(|id| {
                let f = plan.field(id);
                format!("{:?}:{}", plan.str(f.name), shape(plan, f.ty))
            })
            .collect();
        if ty.kind == TypeKind::String {
            fields.sort_unstable();
        }
        format!(
            "{:?}({})[{}]",
            ty.kind,
            ty.elem.map(|id| shape(plan, id)).unwrap_or_default(),
            fields.join(",")
        )
    }
    format!(
        "({})->{}",
        source
            .params
            .iter()
            .map(|id| shape(plan, plan.source_param(id).ty))
            .collect::<Vec<_>>()
            .join(","),
        shape(plan, source.ty)
    )
}

fn copy_type(builder: &mut PlanBuilder, from: &Plan, id: TypesId) -> TypesId {
    let ty = from.type_(id);
    match ty.kind {
        TypeKind::Record => {
            let fields: Vec<_> = ty
                .fields
                .iter()
                .map(|id| {
                    let f = from.field(id);
                    (from.str(f.name), copy_type(builder, from, f.ty))
                })
                .collect();
            builder.record(from.str(ty.name), &fields)
        }
        TypeKind::List | TypeKind::Option => {
            let inner = copy_type(builder, from, ty.elem.expect("element"));
            if ty.kind == TypeKind::List {
                builder.list(inner)
            } else {
                builder.option(inner)
            }
        }
        TypeKind::String if !ty.fields.is_empty() => builder.named_string_enum(
            from.str(ty.name),
            &ty.fields
                .iter()
                .map(|id| from.str(from.field(id).name).to_owned())
                .collect::<Vec<_>>(),
        ),
        primitive => builder.primitive(primitive),
    }
}

#[cfg(test)]
mod tests {
    use super::source_plan;
    use crate::snapshot::compile_entries;
    use crate::Manifest;
    use std::path::PathBuf;

    struct App(PathBuf);
    impl App {
        fn new(name: &str) -> Self {
            static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "exact-snapshot-enum-{name}-{}-{n}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            let push_src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packages/push");
            let push_dst = path.join("node_modules/@exact/push");
            std::fs::create_dir_all(push_dst.parent().unwrap()).unwrap();
            #[cfg(unix)]
            std::os::unix::fs::symlink(push_src.canonicalize().unwrap(), &push_dst).unwrap();
            #[cfg(windows)]
            std::os::windows::fs::symlink_dir(push_src.canonicalize().unwrap(), &push_dst).unwrap();
            Self(path.canonicalize().unwrap())
        }
    }
    impl Drop for App {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn widget_props_admit_reordered_enum_members_and_refuse_different_sets() {
        let app = App::new("props-enum-order");
        std::fs::write(
            app.0.join("app.json"),
            r#"{
  "name": "App",
  "app": { "id": "com.example.app", "name": "App" },
  "widgets": [
    {
      "kind": "push-direct",
      "component": "PushDirect",
      "families": ["systemSmall"],
      "props": "PushPermissionStatus",
      "preview": { "available": true, "state": "granted" },
      "refresh": "refreshDirect"
    }
  ]
}"#,
        )
        .unwrap();
        std::fs::write(
            app.0.join("app.contract"),
            r#"use PushPermissionStatus from "@exact/push"

component App
  view
    text "app"

component PushDirect
  props
    available: bool
    state: enum<"granted", "prompt", "denied", "unknown">
  view
    text `${available}:${state}`
"#,
        )
        .unwrap();

        let manifest = Manifest::read(&app.0).unwrap();
        compile_entries(&app.0, &manifest)
            .unwrap_or_else(|e| panic!("expected widget entry to compile: {e:?}"));

        // A widget prop enum with a different member set is still refused with snapshot-entry.
        std::fs::write(
            app.0.join("app.contract"),
            r#"use PushPermissionStatus from "@exact/push"

component App
  view
    text "app"

component PushDirect
  props
    available: bool
    state: enum<"granted", "denied">
  view
    text `${available}:${state}`
"#,
        )
        .unwrap();
        let errors = compile_entries(&app.0, &manifest).unwrap_err();
        assert!(
            errors.iter().any(|e| e.id == "snapshot-entry"),
            "{errors:?}"
        );
    }

    #[test]
    fn shared_refresh_sorts_enum_members_and_preserves_record_field_order() {
        let app = App::new("shared-refresh");
        std::fs::write(
            app.0.join("app.json"),
            r#"{
  "name": "App",
  "app": { "id": "com.example.app", "name": "App" },
  "widgets": [
    {
      "kind": "card-a",
      "component": "CardA",
      "families": ["systemSmall"],
      "props": "CardAProps",
      "preview": { "status": { "available": true, "state": "granted" }, "title": "A" },
      "refresh": "refreshCard"
    },
    {
      "kind": "card-b",
      "component": "CardB",
      "families": ["systemSmall"],
      "props": "CardBProps",
      "preview": { "status": { "available": true, "state": "granted" }, "title": "B" },
      "refresh": "refreshCard"
    }
  ]
}"#,
        )
        .unwrap();
        std::fs::write(
            app.0.join("app.contract"),
            r#"use PushPermissionStatus from "@exact/push"

shape LegacyPushStatus
  available: bool
  state: enum<"granted", "prompt", "denied", "unknown">

shape CardAProps
  status: PushPermissionStatus
  title: string

shape CardBProps
  status: LegacyPushStatus
  title: string

component App
  view
    text "app"

component CardA
  props
    status: PushPermissionStatus
    title: string
  view
    text `${title}:${status.state}`

component CardB
  props
    status: LegacyPushStatus
    title: string
  view
    text `${title}:${status.state}`
"#,
        )
        .unwrap();

        let manifest = Manifest::read(&app.0).unwrap();
        let entries = compile_entries(&app.0, &manifest)
            .unwrap_or_else(|e| panic!("expected widget entries to compile: {e:?}"));
        let main = crate::compile_path(&app.0.join("app.contract")).unwrap();
        source_plan(&entries, &main)
            .unwrap_or_else(|e| panic!("expected shared refresh to match: {e}"));

        // Swapping record field order in a shared refresh must still fail.
        std::fs::write(
            app.0.join("app.contract"),
            r#"use PushPermissionStatus from "@exact/push"

shape CardAProps
  status: PushPermissionStatus
  title: string

shape CardBProps
  title: string
  status: PushPermissionStatus

component App
  view
    text "app"

component CardA
  props
    status: PushPermissionStatus
    title: string
  view
    text `${title}:${status.state}`

component CardB
  props
    title: string
    status: PushPermissionStatus
  view
    text `${title}:${status.state}`
"#,
        )
        .unwrap();
        let swapped_entries = compile_entries(&app.0, &manifest).unwrap();
        let swapped_main = crate::compile_path(&app.0.join("app.contract")).unwrap();
        assert!(source_plan(&swapped_entries, &swapped_main).is_err());

        // A different enum member set in a shared refresh must still fail.
        std::fs::write(
            app.0.join("app.contract"),
            r#"use PushPermissionStatus from "@exact/push"

shape NarrowPushStatus
  available: bool
  state: enum<"granted", "denied">

shape CardAProps
  status: PushPermissionStatus
  title: string

shape CardBProps
  status: NarrowPushStatus
  title: string

component App
  view
    text "app"

component CardA
  props
    status: PushPermissionStatus
    title: string
  view
    text `${title}:${status.state}`

component CardB
  props
    status: NarrowPushStatus
    title: string
  view
    text `${title}:${status.state}`
"#,
        )
        .unwrap();
        let narrow_entries = compile_entries(&app.0, &manifest).unwrap();
        let narrow_main = crate::compile_path(&app.0.join("app.contract")).unwrap();
        assert!(source_plan(&narrow_entries, &narrow_main).is_err());
    }
}
