//! Typed rejections and the bounded refusal sink.
use crate::Ty;
use contract_syntax::Span;

/// A typed rejection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeError {
    /// Stable id.
    pub id: &'static str,
    /// What went wrong.
    pub message: String,
    /// Where.
    pub span: Span,
    /// Produced from an unresolved `?` (`Ty::Unknown`) left by an earlier refusal
    /// or provisional scope.
    pub(crate) provisional: bool,
}

impl TypeError {
    /// Construct a non-provisional type error.
    pub fn rejected(id: &'static str, message: impl Into<String>, span: Span) -> Self {
        Self {
            id,
            message: message.into(),
            span,
            provisional: false,
        }
    }

    /// Mark this refusal provisional when `ty` is an unresolved `?`.
    pub(crate) fn provisional_if(mut self, ty: &Ty) -> Self {
        if *ty == Ty::Unknown {
            self.provisional = true;
        }
        self
    }

    /// Mark this refusal provisional when `name` is expansion's `"?"` stand-in
    /// for a value or action a refused use could not supply.
    pub(crate) fn provisional_if_absent(mut self, name: &str) -> Self {
        if name == "?" {
            self.provisional = true;
        }
        self
    }
}

impl std::fmt::Display for TypeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} [{}] {}", self.span, self.id, self.message)
    }
}

/// At most this many refusals from one check: enough to repair a file in
/// one pass, few enough to read.
pub const MAX_REFUSALS: usize = 20;

/// Independent refusals from one check, in the order they were found.
#[derive(Debug, Default)]
pub(crate) struct Sink {
    pub(crate) errors: Vec<TypeError>,
}

impl Sink {
    pub(crate) fn is_provisional(error: &TypeError) -> bool {
        error.provisional
    }

    pub(crate) fn push(&mut self, e: TypeError) {
        // The use checks' refusal of a missing prop or an unknown component
        // repeats expansion's at the same use.
        fn same(id: &'static str) -> &'static str {
            match id {
                "type-missing-prop" => "syntax-missing-prop",
                "type-unknown-component" => "syntax-unknown-component",
                id => id,
            }
        }
        if self.errors.len() >= MAX_REFUSALS
            || (!self.errors.is_empty() && Self::is_provisional(&e))
            || self
                .errors
                .iter()
                .any(|x| same(x.id) == same(e.id) && x.span == e.span)
        {
            return;
        }
        self.errors.push(e);
    }

    /// The type, or `?` once the refusal is recorded.
    pub(crate) fn keep(&mut self, result: Result<Ty, TypeError>) -> Ty {
        result.unwrap_or_else(|e| {
            self.push(e);
            Ty::Unknown
        })
    }

    pub(crate) fn keep_unit(&mut self, result: Result<(), TypeError>) {
        if let Err(e) = result {
            self.push(e);
        }
    }
}

pub(crate) fn err<T>(
    id: &'static str,
    message: impl Into<String>,
    span: Span,
) -> Result<T, TypeError> {
    Err(TypeError::rejected(id, message, span))
}

pub(crate) fn err_if_unknown<T>(
    ty: &Ty,
    id: &'static str,
    message: impl Into<String>,
    span: Span,
) -> Result<T, TypeError> {
    Err(TypeError::rejected(id, message, span).provisional_if(ty))
}
