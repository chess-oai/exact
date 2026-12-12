//! Bake the first frame through the exact candidate Rust Wasm artifact.
//! No compiler or bake implementation is linked into an app. LLP 1029.000.
mod ts_proxy;

use exact_logic::exact_plan::Plan;
use exact_runner::{DataError, DataSource, Value};
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::io::{BufRead, Read, Write};
use std::path::Path;
use std::rc::Rc;

struct Admitted {
    app: String,
    grants: String,
}
impl DataSource for Admitted {
    fn app_id(&self) -> &str {
        &self.app
    }
    fn grants(&self) -> &str {
        &self.grants
    }
    fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::Unavailable(
            "the candidate module must be active at bake".into(),
        ))
    }
}
fn card(file: &str, bytes: &[u8]) -> serde_json::Value {
    serde_json::json!({"file":file,"bytes":bytes.len(),"sha256":format!("{:x}",Sha256::digest(bytes))})
}
fn write_web_output(
    mut baked: contract::web_bake::WebBaked,
    original_app_id: String,
    out: &str,
    answers_out: Option<&Path>,
) -> Result<(), String> {
    if let Some(path) = answers_out {
        if baked.answers.is_empty() {
            let _ = std::fs::remove_file(path);
        } else {
            std::fs::write(path, baked.answers.encode()).map_err(|e| e.to_string())?;
        }
    }
    // Preserve the unbaked plan's app_id so `.gen/nodes.json` matches the
    // unbaked `app.plan` consumed by the Rust renderer even under variants or
    // `--resolved-app-id`.
    baked.plan.app_id = original_app_id;
    std::fs::write(out, baked.plan.encode()).map_err(|e| e.to_string())
}
/// A web JS build's bake (expo/exact#3608): run a fresh module session for
/// each static client route and locale, retaining launch answers by row and
/// arguments and refusing any `else source()` row the build cannot answer
/// deterministically.
fn bake_web(
    plan: Plan,
    original_app_id: String,
    delivery: exact_runner::Delivery,
    fresh: impl Fn() -> Result<exact_logic::Swappable<Admitted>, String>,
    out: &str,
    answers_out: Option<&Path>,
) -> Result<(), String> {
    let else_rows = contract::web_bake::rust_else_rows(&plan, None);
    if else_rows.is_empty() && contract::web_bake::exceeds_pass_bound(&plan) {
        eprintln!("warning: the first frame shows none of the Rust module's answers, which the page asks once it loads: route×locale passes exceed the web-bake bound");
        return Ok(());
    }
    // The page's engine runs what this interpreter may refuse: with no row that
    // must answer now, the page asks every row once the module loads.
    let first = match fresh() {
        Ok(module) => module,
        Err(error) => {
            let why = format!("the build cannot run the module ({error})");
            contract::web_bake::refuse(&else_rows, &why)?;
            eprintln!("warning: the first frame shows none of the Rust module's answers, which the page asks once it loads: {why}");
            return Ok(());
        }
    };
    let mut first = Some(first);
    let baked = contract::web_bake::bake_with_options(
        plan,
        || match first.take() {
            Some(module) => Ok(module),
            None => fresh().map_err(|error| {
                let why = format!("the build cannot run the module ({error})");
                contract::web_bake::refuse(&else_rows, &why)
                    .err()
                    .unwrap_or(why)
            }),
        },
        contract::web_bake::BakeOptions {
            delivery,
            ..contract::web_bake::BakeOptions::default()
        },
    )?;
    write_web_output(baked, original_app_id, out, answers_out)
}
/// Validate Rust-owned `else source()` rows for a mixed (`app.ts` + Rust) web
/// JS build through `exact_data::Mixed` and `ts_proxy::TsProxy` without baking
/// them into the plan, since the mixed page already loads Wasm before mounting
/// and executes them live against the provider (expo/exact#3608).
#[allow(clippy::too_many_arguments)]
fn bake_web_mixed(
    plan: Plan,
    plan_path: &Path,
    delivery: exact_runner::Delivery,
    fresh: impl Fn() -> Result<exact_logic::Swappable<Admitted>, String>,
    compat: &serde_json::Value,
    script: &Path,
    ts_runner: &Path,
) -> Result<(), String> {
    let rust_sources: Vec<String> = compat["inputs"]["rustSources"]
        .as_array()
        .ok_or("compat has no rustSources")?
        .iter()
        .map(|v| {
            v.as_str()
                .map(str::to_owned)
                .ok_or_else(|| "rustSources entries must be strings".to_string())
        })
        .collect::<Result<_, _>>()?;
    let else_rows = contract::web_bake::rust_else_rows(&plan, Some(&rust_sources));
    if else_rows.is_empty() {
        return Ok(());
    }
    let first_rust = match fresh() {
        Ok(source) => source,
        Err(error) => {
            let why = format!("the build cannot run the module ({error})");
            contract::web_bake::refuse(&else_rows, &why)?;
            return Ok(());
        }
    };
    let fatal = Rc::new(RefCell::new(None));
    let proxy = Rc::new(RefCell::new(ts_proxy::TsProxy::spawn(
        ts_runner,
        script,
        plan_path,
        Rc::clone(&fatal),
    )?));
    let js_secrets = contract::web_bake::secret_names(proxy.borrow().grants());
    let rust_secrets = contract::web_bake::secret_names(first_rust.grants());
    let ts_sources = contract::typescript_sources(&plan, &rust_sources);
    let ts_refs: Vec<&str> = ts_sources.iter().map(String::as_str).collect();
    let rust_refs: Vec<&str> = rust_sources.iter().map(String::as_str).collect();
    let mut first_rust = Some(first_rust);
    let mut pass_index = 0usize;
    let _ = contract::web_bake::bake_with_options(
        plan,
        || {
            let rust = match first_rust.take() {
                Some(source) => source,
                None => fresh().map_err(|error| {
                    let why = format!("the build cannot run the module ({error})");
                    contract::web_bake::refuse(&else_rows, &why)
                        .err()
                        .unwrap_or(why)
                })?,
            };
            if pass_index > 0 {
                proxy.borrow_mut().reset()?;
            }
            pass_index += 1;
            let js = ts_proxy::TsProxyHandle::new(Rc::clone(&proxy));
            exact_data::Mixed::new(js, rust, &ts_refs, &rust_refs)
                .map_err(|e| format!("mixed composition: {e}"))
        },
        contract::web_bake::BakeOptions {
            rust_sources: Some(&rust_sources),
            js_secrets: Some(js_secrets),
            rust_secrets: Some(rust_secrets),
            validate_only: true,
            delivery,
            fatal: Some(fatal),
        },
    )?;
    Ok(())
}
fn bake(args: &[String]) -> Result<(), String> {
    const USAGE: &str = "usage: exact-logic-bake <app.contract|app.plan> <app.module.wasm> <compat.json> <output.plan> [--map] [--answers <out.answers>] [--ts <script.js> --ts-runner <exact-js-bake>]";
    if args.len() < 4 {
        return Err(USAGE.into());
    }
    let mut mapped = false;
    let mut answers_out: Option<&Path> = None;
    let mut ts_script: Option<&Path> = None;
    let mut ts_runner: Option<&Path> = None;
    let mut i = 4;
    while i < args.len() {
        match args[i].as_str() {
            "--map" => {
                mapped = true;
                i += 1;
            }
            "--answers" if i + 1 < args.len() => {
                answers_out = Some(Path::new(&args[i + 1]));
                i += 2;
            }
            "--ts" if i + 1 < args.len() => {
                ts_script = Some(Path::new(&args[i + 1]));
                i += 2;
            }
            "--ts-runner" if i + 1 < args.len() => {
                ts_runner = Some(Path::new(&args[i + 1]));
                i += 2;
            }
            _ => return Err(USAGE.into()),
        }
    }
    let web = args[0].ends_with(".plan");
    if ts_script.is_some() != ts_runner.is_some() {
        return Err("--ts and --ts-runner must be given together".into());
    }
    if (ts_script.is_some() || answers_out.is_some()) && !web {
        return Err("--ts and --answers require a compiled <app.plan> input".into());
    }
    if mapped && web {
        return Err("--map requires an <app.contract> input".into());
    }
    // Every independent refusal, one after another as `contract build`
    // prints them: the Rust producer relays them to the dev overlay.
    let (mut plan, map) = if web {
        let bytes = std::fs::read(&args[0]).map_err(|e| e.to_string())?;
        (Plan::decode(&bytes).map_err(|e| e.to_string())?, None)
    } else {
        contract::compile_path_all(Path::new(&args[0]), mapped).map_err(|errors| {
            errors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n")
        })?
    };
    let bytes = std::fs::read(&args[1]).map_err(|e| e.to_string())?;
    let compat_text = std::fs::read_to_string(&args[2]).map_err(|e| e.to_string())?;
    let compat: serde_json::Value =
        serde_json::from_str(&compat_text).map_err(|e| e.to_string())?;
    let delivery = exact_runner::Delivery::default().with_compat(&compat_text);
    let app = compat["inputs"]["app"]
        .as_str()
        .ok_or("compat has no app")?
        .to_owned();
    let grants = compat["inputs"]["rustGrants"]
        .as_str()
        .ok_or("compat has no Rust source grants")?
        .to_owned();
    let ceiling = compat["inputs"]["grantCeiling"]
        .as_str()
        .ok_or("compat has no grant ceiling")?;
    let admitted: Vec<_> = ceiling
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if grants
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .any(|line| !admitted.contains(&line))
    {
        return Err("Rust source grants exceed the app ceiling".into());
    }
    let original_app_id = plan.app_id.clone();
    plan.app_id.clone_from(&app);
    let encoded = plan.encode();
    let receipt = serde_json::json!({"version":1,"kind":"rust","abi":exact_logic::ABI,"appId":app,"grants":grants,"target":"wasm32-unknown-unknown","executor":"wasm","plan":card("app.plan",&encoded),"module":card("app.module.wasm",&bytes)});
    let fresh = || {
        let mut swappable = exact_logic::Swappable::wasm(Admitted {
            app: app.clone(),
            grants: grants.clone(),
        });
        if let Some(base) = compat["inputs"]["variant"]["base"].as_str() {
            swappable = swappable.named_variant(&app, base);
        }
        let mut source = swappable
            .replacement(&encoded, &receipt.to_string(), bytes.clone())
            .map_err(|e| format!("module admission: {e:?}"))?;
        source
            .activate()
            .map_err(|e| format!("module activation: {e:?}"))?;
        Ok::<_, String>(source)
    };
    if let (Some(script), Some(runner)) = (ts_script, ts_runner) {
        return bake_web_mixed(
            plan,
            Path::new(&args[0]),
            delivery,
            fresh,
            &compat,
            script,
            runner,
        );
    }
    if web {
        return bake_web(
            plan,
            original_app_id,
            delivery,
            fresh,
            &args[3],
            answers_out,
        );
    }
    let entries =
        contract::snapshot::entries(Path::new(&args[0]).parent().unwrap_or(Path::new(".")))?;
    let baked = contract::snapshot::bake_app(&entries, plan, fresh()?, fresh()?)
        .map_err(|e| {
            map.as_ref().map_or_else(
                || format!("bake: {e:?}"),
                |map| map.bake_error(&e).to_string(),
            )
        })?
        .encode();
    // The caller owns a private output directory and publishes only after this
    // request succeeds. A map failure must not report a complete candidate.
    if let Some(map) = map {
        std::fs::write(format!("{}.map.json", args[3]), map.json(&baked))
            .map_err(|e| e.to_string())?;
    }
    contract::snapshot::write_entries(
        &entries,
        Path::new(&args[3]).parent().unwrap_or(Path::new(".")),
    )?;
    std::fs::write(&args[3], baked).map_err(|e| e.to_string())
}
fn serve() -> Result<(), String> {
    let mut input = std::io::stdin().lock();
    let mut output = std::io::stdout().lock();
    writeln!(
        output,
        "{}",
        serde_json::json!({"ready":true,"pid":std::process::id()})
    )
    .map_err(|e| e.to_string())?;
    output.flush().map_err(|e| e.to_string())?;
    loop {
        let mut line = Vec::new();
        let count = input
            .by_ref()
            .take(1024 * 1024)
            .read_until(b'\n', &mut line)
            .map_err(|e| e.to_string())?;
        if count == 0 {
            return Ok(());
        }
        if line.last() != Some(&b'\n') {
            return Err("unterminated or oversized bake request".into());
        }
        let result = serde_json::from_slice::<Vec<String>>(&line)
            .map_err(|e| e.to_string())
            .and_then(|args| bake(&args));
        let reply = match result {
            Ok(()) => serde_json::json!({"ok":true}),
            Err(error) => serde_json::json!({"ok":false,"error":error}),
        };
        writeln!(output, "{reply}").map_err(|e| e.to_string())?;
        output.flush().map_err(|e| e.to_string())?;
    }
}
fn main() {
    contract::output::blocking_output();
    let args: Vec<_> = std::env::args().skip(1).collect();
    let result = if args == ["--serve"] {
        serve()
    } else {
        bake(&args)
    };
    if let Err(error) = result {
        eprintln!("Rust module bake: {error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::bake;

    fn leb_u32(mut v: u32, out: &mut Vec<u8>) {
        loop {
            let mut b = (v & 0x7f) as u8;
            v >>= 7;
            if v != 0 {
                b |= 0x80;
            }
            out.push(b);
            if v == 0 {
                break;
            }
        }
    }

    fn leb_i32(mut v: i32, out: &mut Vec<u8>) {
        loop {
            let b = (v & 0x7f) as u8;
            v >>= 7;
            let done = (v == 0 && (b & 0x40) == 0) || (v == -1 && (b & 0x40) != 0);
            out.push(if done { b } else { b | 0x80 });
            if done {
                break;
            }
        }
    }

    fn section(id: u8, body: &[u8], out: &mut Vec<u8>) {
        out.push(id);
        leb_u32(body.len() as u32, out);
        out.extend_from_slice(body);
    }

    /// Minimal valid Wasm module implementing `exact_logic`'s ABI with the given
    /// metadata `app_id` and empty grants (handling op 0 metadata and op 1 unit).
    fn metadata_wasm(app_id: &str) -> Vec<u8> {
        let mut meta = exact_logic::exact_plan::bytes::Writer::default();
        meta.u32(exact_logic::ABI);
        meta.u8(0);
        meta.string(app_id);
        meta.string("");
        let meta = meta.into_vec();

        let mut unit = exact_logic::exact_plan::bytes::Writer::default();
        unit.u32(exact_logic::ABI);
        unit.u8(1);
        unit.u8(0);
        exact_runner::Value::Unit.encode(&mut unit);
        let unit = unit.into_vec();

        let mut out = b"\0asm\x01\0\0\0".to_vec();
        // Type section (id 1):
        // 0: () -> i32, 1: (i32) -> (), 2: (i32) -> i32, 3: (i32, i32) -> (), 4: (i32, i32, i32) -> i32
        let types: &[u8] = &[
            5, // count
            0x60, 0, 1, 0x7f, // () -> i32
            0x60, 1, 0x7f, 0, // (i32) -> ()
            0x60, 1, 0x7f, 1, 0x7f, // (i32) -> i32
            0x60, 2, 0x7f, 0x7f, 0, // (i32, i32) -> ()
            0x60, 3, 0x7f, 0x7f, 0x7f, 1, 0x7f, // (i32, i32, i32) -> i32
        ];
        section(1, types, &mut out);

        // Function section (id 3): 9 functions
        // 0: abi, 1: stateless, 2: create, 3: destroy, 4: alloc, 5: dealloc, 6: output, 7: output_len, 8: call
        section(3, &[9, 0, 0, 0, 1, 2, 3, 2, 2, 4], &mut out);

        // Memory section (id 5): min 1 page
        section(5, &[1, 0, 1], &mut out);

        // Global section (id 6): two mutable i32 globals ($out = 0, $len = 0)
        section(
            6,
            &[2, 0x7f, 1, 0x41, 0, 0x0b, 0x7f, 1, 0x41, 0, 0x0b],
            &mut out,
        );

        // Export section (id 7)
        let mut exports = vec![10u8];
        let push_export = |buf: &mut Vec<u8>, name: &str, kind: u8, idx: u32| {
            leb_u32(name.len() as u32, buf);
            buf.extend_from_slice(name.as_bytes());
            buf.push(kind);
            leb_u32(idx, buf);
        };
        push_export(&mut exports, "memory", 2, 0);
        push_export(&mut exports, "exact_logic_abi", 0, 0);
        push_export(&mut exports, "exact_logic_stateless", 0, 1);
        push_export(&mut exports, "exact_logic_create", 0, 2);
        push_export(&mut exports, "exact_logic_destroy", 0, 3);
        push_export(&mut exports, "exact_logic_alloc", 0, 4);
        push_export(&mut exports, "exact_logic_dealloc", 0, 5);
        push_export(&mut exports, "exact_logic_output", 0, 6);
        push_export(&mut exports, "exact_logic_output_len", 0, 7);
        push_export(&mut exports, "exact_logic_call", 0, 8);
        section(7, &exports, &mut out);

        // Code section (id 10)
        let mut code = vec![9u8];
        let push_body = |buf: &mut Vec<u8>, instrs: &[u8]| {
            let body_len = 1 + instrs.len() + 1;
            leb_u32(body_len as u32, buf);
            buf.push(0); // 0 locals
            buf.extend_from_slice(instrs);
            buf.push(0x0b); // end
        };
        let mut abi_fn = vec![0x41];
        leb_i32(exact_logic::ABI as i32, &mut abi_fn);
        push_body(&mut code, &abi_fn); // 0: abi
        push_body(&mut code, &[0x41, 1]); // 1: stateless = 1
        push_body(&mut code, &[0x41, 1]); // 2: create = 1
        push_body(&mut code, &[]); // 3: destroy
        let mut alloc_fn = vec![0x41];
        leb_i32(4096, &mut alloc_fn);
        push_body(&mut code, &alloc_fn); // 4: alloc = 4096
        push_body(&mut code, &[]); // 5: dealloc
        push_body(&mut code, &[0x23, 0]); // 6: output -> global.get 0
        push_body(&mut code, &[0x23, 1]); // 7: output_len -> global.get 1
                                          // 8: call(session, ptr, len): if mem[ptr + 4] == 0 => (0, meta.len()) else (128, unit.len()); return 0
        let mut call_fn = vec![
            0x20, 1, // local.get 1
            0x2d, 0, 4,    // i32.load8_u align=0 offset=4
            0x45, // i32.eqz
            0x04, 0x40, // if (void)
            0x41, 0, 0x24, 0, // global.set 0 = 0
            0x41,
        ];
        leb_i32(meta.len() as i32, &mut call_fn);
        call_fn.extend_from_slice(&[
            0x24, 1,    // global.set 1 = meta.len()
            0x05, // else
            0x41,
        ]);
        leb_i32(128, &mut call_fn);
        call_fn.extend_from_slice(&[0x24, 0, 0x41]);
        leb_i32(unit.len() as i32, &mut call_fn);
        call_fn.extend_from_slice(&[
            0x24, 1,    // global.set 1 = unit.len()
            0x0b, // end if
            0x41, 0, // return 0
        ]);
        push_body(&mut code, &call_fn);
        section(10, &code, &mut out);

        // Data section (id 11): meta at 0, unit at 128
        let mut data = vec![2u8];
        for (offset, bytes) in [(0i32, &meta), (128i32, &unit)] {
            data.push(0); // memidx 0
            data.push(0x41);
            leb_i32(offset, &mut data);
            data.push(0x0b);
            leb_u32(bytes.len() as u32, &mut data);
            data.extend_from_slice(bytes);
        }
        section(11, &data, &mut out);
        out
    }

    #[test]
    fn variant_compat_admits_module_naming_base_app_and_refuses_mismatch() {
        let dir =
            std::env::temp_dir().join(format!("exact-logic-bake-variant-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let contract = dir.join("app.contract");
        let wasm = dir.join("app.module.wasm");
        let compat = dir.join("compat.json");
        let out = dir.join("out.plan");
        std::fs::write(&contract, "component App\n  view\n    text \"ok\"\n").unwrap();
        std::fs::write(&wasm, metadata_wasm("test.variant")).unwrap();
        let args = vec![
            contract.to_string_lossy().into_owned(),
            wasm.to_string_lossy().into_owned(),
            compat.to_string_lossy().into_owned(),
            out.to_string_lossy().into_owned(),
        ];

        // Variant compat carrying `inputs.variant.base == "test.variant"` admits the module.
        std::fs::write(
            &compat,
            serde_json::json!({
                "inputs": {
                    "app": "test.variant.dev",
                    "variant": { "name": "dev", "base": "test.variant" },
                    "rustGrants": "",
                    "grantCeiling": ""
                }
            })
            .to_string(),
        )
        .unwrap();
        bake(&args).expect("variant compat must admit module naming base app id");
        assert!(out.is_file());

        // Without `inputs.variant.base`, a module naming `"test.variant"` is refused for `"test.variant.dev"`.
        std::fs::write(
            &compat,
            serde_json::json!({
                "inputs": {
                    "app": "test.variant.dev",
                    "rustGrants": "",
                    "grantCeiling": ""
                }
            })
            .to_string(),
        )
        .unwrap();
        let err = bake(&args).expect_err("non-variant compat must refuse different app id");
        assert!(err.contains("module activation"), "{err}");

        // A variant naming an unrelated base is still refused.
        std::fs::write(
            &compat,
            serde_json::json!({
                "inputs": {
                    "app": "test.variant.dev",
                    "variant": { "name": "dev", "base": "test.other" },
                    "rustGrants": "",
                    "grantCeiling": ""
                }
            })
            .to_string(),
        )
        .unwrap();
        let err = bake(&args).expect_err("unrelated variant base must be refused");
        assert!(err.contains("module activation"), "{err}");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
