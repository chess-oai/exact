//! Pictures of a package's `img` scheme through the shell (LLP 1133.019 D2,
//! D11 item 1): what the image sync asks for (`image/package.rs`) is
//! admitted by the runner, then asked of the reader's extension as a module
//! request (`{"extension", "picture", "width", "height", "fit", "owned",
//! "agent"}`), which answers with its pixels ([`Presenter::picture_answered`])
//! or why it has none. A refusal empties the box, as an unresolved image.
use super::*;

/// The one host whose shell serves package pictures through this door: the
/// Android reader.
const TARGET: &str = "android";

impl<D: DataSource> Presenter<D> {
    /// The plan's picture schemes, served by the shell's extensions from now
    /// on (`CanvasHost::bind_extensions`).
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub(crate) fn bind_pictures(&mut self) {
        let schemes = self.host.runner().picture_schemes();
        self.images.set_package_schemes(schemes);
        self.images.settled = None;
        self.resync_pictures();
    }

    /// The image sync again, outside a commit: what was announced or bound
    /// is asked for now.
    fn resync_pictures(&mut self) {
        self.dirty = true;
        if let Some(e) = self.sync_images() {
            self.host.log(e);
        }
    }

    /// Remove `drop_ids` from `requests.waiting`, suppressing any still queued
    /// and sending a cancel message to the shell for any already dispatched.
    fn retire_picture_ids(&mut self, drop_ids: Vec<u32>) {
        if drop_ids.is_empty() {
            return;
        }
        for id in &drop_ids {
            self.requests.waiting.remove(id);
        }
        let mut suppressed = Vec::new();
        self.requests.queued.retain(|(id, _)| {
            if drop_ids.contains(id) {
                suppressed.push(*id);
                false
            } else {
                true
            }
        });
        let mut notified = false;
        for id in drop_ids {
            if suppressed.contains(&id) {
                continue;
            }
            let _ = self.queue(Request::CancelPicture(id));
            notified = true;
        }
        if notified {
            self.executor.notify();
        }
    }

    /// Drop queued shell requests and release waiting entries for package
    /// tickets retired by hide, replacement, removal, or revocation (LLP 1145 D5).
    pub(crate) fn retire_pictures(&mut self) {
        let retired = self.images.take_retired_package_tickets();
        if retired.is_empty() {
            return;
        }
        let drop_ids: Vec<u32> = self
            .requests
            .waiting
            .iter()
            .filter_map(|(&id, w)| match w {
                Waiting::Picture { ticket, .. } if retired.contains(ticket) => Some(id),
                _ => None,
            })
            .collect();
        self.retire_picture_ids(drop_ids);
    }

    /// The image store is being replaced (activated update or development
    /// reload): retire every old picture request so no queued ask or late
    /// shell reply reaches the new generation (LLP 1145 D5).
    pub(crate) fn pictures_replaced(&mut self) {
        let _ = self.images.take_retired_package_tickets();
        let drop_ids: Vec<u32> = self
            .requests
            .waiting
            .iter()
            .filter_map(|(&id, w)| matches!(w, Waiting::Picture { .. }).then_some(id))
            .collect();
        self.retire_picture_ids(drop_ids);
    }

    /// The pictures the last image sync asked for: each admitted and asked
    /// of the shell, or refused. The boxes a refusal empties.
    pub(crate) fn pictures_out(&mut self) -> Vec<crate::image::Report> {
        self.retire_pictures();
        let mut reports = Vec::new();
        let mut asked = false;
        for ask in self.images.package_asks() {
            let admitted = (self.host.runner_mut())
                .admit_picture(&ask.source, TARGET)
                .unwrap_or_default();
            let refusal = match admitted["error"].as_str() {
                Some(_) => Some(admitted["message"].as_str().unwrap_or("refused").to_owned()),
                None if !self.requests.shell => Some("no shell serves pictures".into()),
                None => None,
            };
            if let Some(why) = refusal {
                reports.extend(
                    self.images
                        .package_answer(ask.ticket, Err(crate::image::PackageError::Refused(why))),
                );
                continue;
            }
            let body = serde_json::json!({
                "extension": admitted["extension"],
                "picture": ask.source,
                "width": ask.width,
                "height": ask.height,
                "fit": ask.fit,
                "owned": admitted["owned"].as_bool().unwrap_or(false),
                "agent": admitted["agent"],
            });
            let id = self.queue(Request::Module(body.to_string()));
            (self.requests.waiting).insert(
                id,
                Waiting::Picture {
                    generation: self.images.generation(),
                    ticket: ask.ticket,
                },
            );
            asked = true;
        }
        if asked {
            self.executor.notify();
        }
        reports
    }

    /// The shell's answer to picture request `id`: its pixels, RGBA
    /// premultiplied, or the implementation's error. Whether it waited.
    pub fn picture_answered(&mut self, id: u32, answer: Result<tiny_skia::Pixmap, String>) -> bool {
        self.picture_answered_sized(id, answer.map(crate::image::PackagePicture::from))
    }

    /// The shell's answer to picture request `id`, carrying natural dimensions
    /// apart from the returned pixels when known.
    pub fn picture_answered_sized(
        &mut self,
        id: u32,
        answer: Result<crate::image::PackagePicture, String>,
    ) -> bool {
        let Some(&Waiting::Picture { generation, ticket }) = self.requests.waiting.get(&id) else {
            return false;
        };
        self.requests.waiting.remove(&id);
        if generation != self.images.generation() {
            return false;
        }
        let reports = (self.images)
            .package_answer_sized(ticket, answer.map_err(crate::image::PackageError::Failed));
        self.apply_reports(reports);
        true
    }

    /// An implementation announced picture `source` changed (asked again)
    /// or revoked it (every box showing it emptied), as
    /// `ExtensionContext.revokePicture` and `changedPicture` say.
    pub fn picture_changed(&mut self, source: &str, revoked: bool) {
        if !revoked {
            self.images.file_changed(source);
            self.host.canvas_picture_changed(source, &mut self.images);
        }
        let reports = self.images.package_changed(source, revoked);
        self.retire_pictures();
        self.apply_reports(reports);
        self.resync_pictures();
    }

    /// A picture request cancelled, or answered with JSON (`{"error"}`)
    /// instead of pixels: JSON errors fail the assignment and empty the box,
    /// while a shell cancellation retries after the next commit without
    /// emitting `error` (LLP 1145 D5).
    pub(super) fn picture_cancelled(&mut self, generation: u64, ticket: u64, answer: Option<&str>) {
        if generation != self.images.generation() {
            return;
        }
        let outcome = match answer {
            None => crate::image::PackageError::Cancelled,
            Some(body) => {
                let why = serde_json::from_str::<serde_json::Value>(body)
                    .ok()
                    .and_then(|v| v["error"].as_str().map(str::to_owned))
                    .unwrap_or_else(|| "cancelled".into());
                crate::image::PackageError::Failed(why)
            }
        };
        let reports = self.images.package_answer(ticket, Err(outcome));
        self.apply_reports(reports);
    }
}

#[cfg(test)]
#[path = "pictures_tests.rs"]
mod tests;
