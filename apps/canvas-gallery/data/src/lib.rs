//! The gallery's Rust capture source exercises the same export as TypeScript.
use exact_plan::Value;
pub use exact_runner::Placement;
use exact_runner::{Answer, DataError, DataSource, Outcome, Request, Store};

pub const APP: &str = "com.exact.canvasgallery";
pub const RUST_SOURCES: &[&str] = &["captureRust"];
#[derive(Default)]
pub struct Capture;
pub type Data<J> = exact_data::Mixed<J, exact_data::Placed<Capture>>;
/// Compose the gallery's TypeScript module with its Rust capture source, naming
/// the Rust half for `javascript`'s app (or its variant `base`, LLP 1030.008 D2).
pub fn mixed<J: DataSource>(javascript: J, placement: Placement, base: Option<&str>) -> Data<J> {
    let app = javascript.app_id().to_owned();
    exact_data::Mixed::new(
        javascript,
        exact_data::Placed::new(Capture, placement).named(&app, base),
        &["capture"],
        RUST_SOURCES,
    )
    .expect("distinct sources of the gallery")
    .with_embedded_rust(|placed| {
        let app = placed.app_id();
        let base = (app != APP).then_some(APP);
        Ok(exact_data::Placed::new(Capture, placed.given_placement()).named(app, base))
    })
}
impl DataSource for Capture {
    fn app_id(&self) -> &str {
        APP
    }
    fn grants(&self) -> &str {
        "fs.write app:/tmp"
    }
    fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(name.into()))
    }
    fn answer(&mut self, _: &mut Store, name: &str, args: &[Value]) -> Result<Answer, DataError> {
        if name != "captureRust" {
            return Err(DataError::UnknownSource(name.into()));
        }
        let [surface, path] = args else {
            return Err(DataError::BadArguments("surface and path".into()));
        };
        let path = path.as_str().unwrap_or("");
        // A `.jpg` path asks for a JPEG, as the TypeScript source does.
        let media_type = if path.ends_with(".jpg") {
            "image/jpeg"
        } else {
            ""
        };
        Ok(Answer::Later(Request::capture_canvas_as(
            surface.as_str().unwrap_or(""),
            path,
            media_type,
            None,
        )))
    }
    fn parse(
        &mut self,
        _: &mut Store,
        _: &str,
        _: &[Value],
        outcome: Outcome,
    ) -> Result<Answer, DataError> {
        let (record, path) = match exact_runner::canvas_capture::captured_image(&outcome) {
            Ok(c) => (
                format!(
                    "{} {}x{} @{} {}",
                    c.path, c.width, c.height, c.scale, c.media_type
                ),
                c.path,
            ),
            Err(e) => (e, String::new()),
        };
        Ok(Answer::Now(Value::record(vec![
            Value::str(&record),
            Value::str(&path),
        ])))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct StubJs {
        app_id: String,
    }
    impl DataSource for StubJs {
        fn app_id(&self) -> &str {
            &self.app_id
        }
        fn grants(&self) -> &str {
            "fs.write app:/tmp"
        }
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }
        fn replacement(&self, _: &[u8], _: &str, _: Vec<u8>) -> Result<Self, DataError> {
            Ok(Self {
                app_id: self.app_id.clone(),
            })
        }
    }

    #[test]
    fn mixed_names_rust_for_variant_and_js_only_replacement() {
        let variant = "com.exact.canvasgallery.beta";
        let current = mixed(
            StubJs {
                app_id: variant.into(),
            },
            Placement::Main,
            Some(APP),
        );
        assert_eq!(current.app_id(), variant);
        let next = current
            .replacement(&[1], r#"{"kind":"javascript"}"#, vec![2])
            .expect("JS-only replacement retains embedded Rust under a variant");
        assert_eq!(next.app_id(), variant);
    }

    #[test]
    #[should_panic(expected = "distinct sources of the gallery")]
    fn mixed_refuses_unrelated_app_identity() {
        let _ = mixed(
            StubJs {
                app_id: "com.example.other".into(),
            },
            Placement::Main,
            None,
        );
    }
}
