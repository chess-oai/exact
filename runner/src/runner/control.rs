//! What a form control's `input` and `change` may carry (LLP 1069.001 D4):
//! the payload its kind reports, held to HTML's rules on every host, so an
//! action's parameter is never a string to parse and an agent's `type`
//! fails the same way wherever it runs.

use super::{ControlValue, DataSource, Runner, RunnerError};
use exact_kernel::{ControlKind, ViewId};
use exact_plan::Value;

impl<D: DataSource> Runner<D> {
    /// The action's payload for a control event at `view`, or the refusal:
    /// a kind mismatch by the event's name, a value the control could never
    /// report with the reason. `reports`: the event is the `change` straight
    /// after the control's own `input`, which carries what the control shows
    /// once that action ran and is no choice of the person's.
    pub(super) fn control_payload(
        &self,
        view: ViewId,
        event: &'static str,
        value: &ControlValue,
        reports: bool,
    ) -> Result<Value, RunnerError> {
        let kind = self
            .kernel
            .node(view)
            .and_then(|n| ControlKind::of(n.node_type, n.props));
        let mismatch = || RunnerError::InvalidEvent { event };
        let invalid = |reason: String| RunnerError::InvalidValue { event, reason };
        match (kind, value) {
            (
                None,
                ControlValue::Text(_)
                | ControlValue::Field(..)
                | ControlValue::Replacement(..)
                | ControlValue::Edit(..),
            )
            | (Some(ControlKind::Checkbox | ControlKind::Switch), ControlValue::Checked(_))
            | (Some(ControlKind::File), ControlValue::Files(_)) => Ok(value.value()),
            // @ref LLP 1069.001 D4 — a select reports the chosen option's
            // value: one of its enabled options, as a menu could choose, or
            // what it shows after its `input` action, which may be a disabled
            // placeholder the action put back or `""` when it cleared the
            // bound value to one with no matching option.
            (Some(ControlKind::Select), ControlValue::Text(chosen)) => {
                let choices = self.kernel.select_choices(view);
                let shown = reports
                    && self.kernel.node(view).is_some_and(|n| {
                        let bound = exact_kernel::control::bound_value(n.node_type, n.props);
                        bound == chosen.as_str()
                            || (chosen.is_empty() && !choices.iter().any(|c| c.value == bound))
                    });
                match choices.iter().find(|c| &c.value == chosen) {
                    Some(c) if !c.disabled || shown => Ok(value.value()),
                    Some(_) => Err(invalid(format!("option {chosen:?} is disabled"))),
                    None if shown => Ok(value.value()),
                    None => Err(invalid(format!(
                        "no option has the value {chosen:?} (options: {})",
                        choices
                            .iter()
                            .map(|c| format!("{:?}", c.value))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ))),
                }
            }
            // A radio reports its own value as it becomes checked (x2apps
            // survey #2): HTML's `value`, `on` when it has none.
            (Some(ControlKind::Radio), ControlValue::Text(text)) => {
                let own = self.kernel.radio_value(view);
                if *text != own {
                    return Err(invalid(format!(
                        "this radio's value is {own:?}, not {text:?}: a radio reports its own"
                    )));
                }
                Ok(value.value())
            }
            // A range reports a number, clamped and snapped as HTML does,
            // whatever a host sent (LLP 1069.001 D4).
            (Some(ControlKind::Range), ControlValue::Text(text)) => {
                let node = self.kernel.node(view).expect("a control");
                let number = exact_num::parse_f64(text.trim())
                    .ok()
                    .filter(|n| n.is_finite())
                    .ok_or_else(|| invalid(format!("{text:?} is not a number")))?;
                Ok(Value::Number(
                    exact_kernel::Range::of(node.props).sanitize(number),
                ))
            }
            // A date control reports HTML's value format, within its `min`
            // and `max`, or empty when cleared.
            (
                Some(kind @ (ControlKind::Date | ControlKind::Time | ControlKind::DateTimeLocal)),
                ControlValue::Text(text),
            ) => {
                let node = self.kernel.node(view).expect("a control");
                let number = kind.date_value(text);
                if !text.is_empty() && number.is_none() {
                    return Err(invalid(format!(
                        "{text:?} is not a {} value (HTML's format: {})",
                        node.props.str(exact_kernel::PropId::Type).unwrap_or(""),
                        match kind {
                            ControlKind::Date => "2026-09-27",
                            ControlKind::Time => "14:30",
                            _ => "2026-09-27T14:30",
                        }
                    )));
                }
                let bound = |id| {
                    node.props
                        .str(id)
                        .and_then(|text| kind.date_value(text).map(|number| (text, number)))
                };
                if let Some(number) = number {
                    let min = bound(exact_kernel::PropId::Min);
                    let max = bound(exact_kernel::PropId::Max);
                    match (kind, min, max) {
                        // HTML's time domain wraps at midnight.
                        (ControlKind::Time, Some((min, lo)), Some((max, hi))) if lo > hi => {
                            if number < lo && number > hi {
                                return Err(invalid(format!(
                                    "{text:?} is outside reversed range {min:?} to {max:?}"
                                )));
                            }
                        }
                        _ => {
                            if let Some((min, _)) = min.filter(|(_, lo)| number < *lo) {
                                return Err(invalid(format!("{text:?} is before min {min:?}")));
                            }
                            if let Some((max, _)) = max.filter(|(_, hi)| number > *hi) {
                                return Err(invalid(format!("{text:?} is after max {max:?}")));
                            }
                        }
                    }
                }
                Ok(value.value())
            }
            _ => Err(mismatch()),
        }
    }
}
