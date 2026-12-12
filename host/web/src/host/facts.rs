//! The page's layout for the geometry facts (LLP 1123 D6): the browser lays
//! the page out, so the glue says when a commit's batch has settled, and the
//! runner answers again each fact whose box that layout moved.

use super::*;

impl<D: DataSource> Host<D> {
    /// After the page laid out a commit's batch: the commit answering the
    /// geometry facts it moved, or nothing when it moved none.
    pub fn geometry_settled(&mut self, mode: u32) -> Option<String> {
        if mode != 0 {
            self.runner.continue_geometry(mode);
        }
        let (receipts, error) = match self.runner.refresh_geometry() {
            Ok(Some(receipt)) => (
                vec![Timed {
                    at_ms: self.now_ms,
                    receipt,
                }],
                None,
            ),
            Ok(None) => return None,
            Err(e) => (vec![], Some(format!("geometry facts: {e:?}"))),
        };
        Some(self.batch_for(&receipts, error.as_deref()))
    }

    pub(super) fn image_hints(
        &self,
        id: ViewId,
        node_type: NodeType,
        props: &mut exact_kernel::SortedMap<String, String>,
    ) {
        if node_type != NodeType::Image {
            return;
        }
        let decoding = element::image_decoding(props.get("decoding").map(String::as_str));
        let repeated = self
            .runner
            .plan_site_of(id)
            .is_some_and(|site| exact_runner::rows::repeated(self.runner.plan(), site));
        if decoding != "sync" && repeated {
            props.insert("loading".into(), "lazy".into());
        } else {
            props.remove("loading");
        }
        props.insert("decoding".into(), decoding.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wasm_agent_masks_host_sections_payload() {
        let plan = contract::compile(
            r#"component App
  view
    column
      input type="password" value="bound-secret"
"#,
        )
        .unwrap();
        let (host, _) = Host::boot(&plan.encode(), (), Default::default(), "/").unwrap();
        let reply = host.agent(
            r#"{"op":"state","passwords":["hunter2"],"mask":{"window":{"title":"hunter2"},"storage":{"store":"bound-secret"},"other":"visible"}}"#,
        );
        assert_eq!(
            reply,
            r#"{"window":{"title":"•••"},"storage":{"store":"•••"},"other":"visible"}"#
        );
    }
}
