//! Why the host refused, and the dev loop's settle window.
use exact_runner::RunnerError;

/// Why the host refused to boot.
#[allow(missing_docs)]
#[derive(Debug)]
pub enum HostError {
    Plan(exact_plan::PlanError),
    Runner(RunnerError),
    Painter(String),
    Layout(String),
    Asset(String),
    PreparingModule,
    /// A module replacement is held while requests and waiting sends settle.
    /// A dev generation retries, then lets them go after [`LET_GO_AFTER`]
    /// (`reload_module`'s `let_go`, LLP 1007 §6).
    RequestsPending,
    /// A delivered generation needs what this binary was not composed with
    /// (LLP 1030.006 D4a): a new binary, never this update.
    Unlinked(String),
    /// A plan uses a surface painted hosts do not honour.
    Unsupported(String),
}

/// Refuse written ARIA numbers, plain atoms and color-input sizing (LLP 1166.001 D3, 1045.000 D3, 1069.011.001 D8).
pub(crate) fn check_supported(plan: &exact_plan::Plan) -> Result<(), HostError> {
    let host = format!("the {} host", std::env::consts::OS);
    let numbers = exact_runner::uses::refuse_aria_numbers(plan, &host).err();
    let atoms = exact_runner::uses::uses_plain_atoms(plan)
        .then(|| format!("`atoms` without `markup=\"markdown\"` is unavailable on {host}"));
    let color_size = exact_runner::uses::color_input_uses_control_size(plan).then(|| {
        "`-exact-control-size` is unavailable on `input type=\"color\"` on painted hosts"
            .to_string()
    });
    let refused: Vec<String> = numbers.into_iter().chain(atoms).chain(color_size).collect();
    if !refused.is_empty() {
        return Err(HostError::Unsupported(refused.join("; ")));
    }
    Ok(())
}

/// How long a dev generation waits for requests and waiting sends to settle.
pub const LET_GO_AFTER: std::time::Duration = std::time::Duration::from_secs(1);

impl std::fmt::Display for HostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_atoms_are_refused_at_painted_boot() {
        let source = "atom mention prefix=\"@\"\ncomponent A\n  view\n    textarea value=\"@ada \" atoms=\"mention\"\n";
        let plan = crate::test_plan(source);
        let boot = |plan: &[u8]| {
            crate::Host::boot(
                plan,
                (),
                Box::new(exact_kernel::MonospaceMeasurer::default()),
                300.,
                200.,
            )
            .map(|_| ())
        };
        let refused = boot(&plan);
        assert!(
            matches!(&refused, Err(HostError::Unsupported(why)) if why.contains("`atoms`")),
            "{refused:?}"
        );
        let markdown = source.replace("atoms=", "markup=\"markdown\" atoms=");
        assert!(
            check_supported(&exact_plan::Plan::decode(&crate::test_plan(&markdown)).unwrap())
                .is_ok()
        );
    }
}
