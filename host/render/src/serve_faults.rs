use super::{asks_agent, Request, Response, Shared};
use exact_runner::runner::faults::{FaultFamily, Faults};

const HOLD_SOURCE: &str = "hold source is unavailable in a render";

pub(super) fn driven(request: &Request, shared: &Shared) -> bool {
    let Some((_, query)) = request.target.split_once('?') else {
        return false;
    };
    !shared.delivery.production
        && asks_agent(query)
        && url::form_urlencoded::parse(query.as_bytes())
            .any(|(key, value)| key == "failFetch" && value == "1")
}

pub(super) fn launch(request: &Request, shared: &Shared) -> Result<Option<Faults>, Response> {
    if !driven(request, shared) {
        return Ok(None);
    }
    let parsed = request
        .faults
        .as_deref()
        .and_then(exact_data::envelope::unbase64)
        .filter(|bytes| !bytes.is_empty() && bytes.len() <= 65536)
        .and_then(|bytes| String::from_utf8(bytes).ok())
        // A hold line is refused even when a later line ends the hold.
        .map(|spec| {
            Faults::parse_admitting(&spec, |family| match family {
                FaultFamily::HoldSource => Err(HOLD_SOURCE.into()),
                _ => Ok(()),
            })
        });
    let message = match parsed {
        Some(Ok(faults)) => return Ok(Some(faults)),
        Some(Err(error)) if error == HOLD_SOURCE => error + "\n",
        Some(Err(error)) if error.starts_with("fault entry kind ") => error + " on the web\n",
        _ => "Invalid fetch fixtures.\n".into(),
    };
    Err(Response::text(400, &message).header("Cache-Control", "no-store"))
}
