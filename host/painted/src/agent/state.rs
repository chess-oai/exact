//! The runner's `state` as a painted host asks for it.
use crate::presenter::Presenter;
use exact_runner::{agent, DataSource};

fn live_passwords<D: DataSource>(presenter: &Presenter<D>) -> Vec<String> {
    let runner = presenter.host().runner();
    let mut passwords = Vec::new();
    for id in agent::password_fields(runner) {
        passwords.push(presenter.field_text(id));
        passwords.extend(presenter.hosted_composing_text(id).map(str::to_owned));
    }
    passwords
}

/// The runner's `state` for `request` at `observed_ms` (the runner's clock when
/// none is given), masking the text of each live password field (LLP 1156.001
/// D6). Text typed into a field that no binding holds is the presenter's, and
/// so is what a hosted field composes. A caller's own `passwords` is not read.
pub(super) fn reply<D: DataSource>(
    presenter: &Presenter<D>,
    request: &str,
    observed_ms: Option<f64>,
) -> String {
    let runner = presenter.host().runner();
    agent::state_masking(
        runner,
        request,
        observed_ms.unwrap_or_else(|| runner.now_ms()),
        live_passwords(presenter),
    )
}

/// Mask every JSON string value in a host-appended `state` section equal to
/// any live password field's value or editor text, unless `request` asks
/// `"reveal": true`.
pub(super) fn mask<D: DataSource>(
    presenter: &Presenter<D>,
    request: &str,
    sections: String,
) -> String {
    if exact_runner::json::field_bool(request, "reveal") {
        return sections;
    }
    agent::mask_passwords(
        presenter.host().runner(),
        live_passwords(presenter),
        sections,
    )
}
