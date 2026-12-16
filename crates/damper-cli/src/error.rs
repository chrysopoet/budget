//! The command's errors. Each has a stable code, for `--json`, and an exit code: 2 when the request
//! was wrong or refused, 1 when something outside the request failed. A refusal to admit is not an
//! error: it is an answer on standard output, with exit code 3.

use std::fmt;
use std::io;

use damper::Error;

/// The exit code of a request that damper refused to admit.
pub const EXIT_REFUSED: u8 = 3;

/// The table of error codes: one row per outcome a caller can match. It generates `code()`, the
/// list `CODES` and the examples the tests use. Its match is exhaustive, so a variant without a row
/// does not compile, and a row cannot be added without its example.
macro_rules! error_codes {
    ($( $($pat:pat_param)|+ => $code:literal, $example:expr; )*) => {
        impl CliError {
            /// The error's identity, as `--json` reports it. Scripts match it; it does not change.
            pub fn code(&self) -> &'static str {
                match self {
                    $( $($pat)|+ => $code, )*
                }
            }
        }

        /// Every code `code()` returns. `damper schema` lists them.
        pub const CODES: &[&str] = &[$($code),*];

        #[cfg(test)]
        fn examples() -> Vec<(CliError, &'static str)> {
            vec![$( ($example, $code) ),*]
        }
    };
}

#[derive(Debug)]
pub enum CliError {
    Usage(String),
    /// A prompt could not be read or written.
    Prompt(io::Error),
    /// A question would be needed, but there is no terminal to ask on. The flag that answers it.
    NoTerminal(&'static str),
    /// The confirmation typed was not the one asked for, so nothing was removed.
    NotConfirmed,
    Damper(Error),
}

#[cfg(test)]
fn unreadable() -> Error {
    Error::unreadable("x", "x")
}

error_codes! {
    CliError::Usage(_) => "usage", CliError::Usage("x".into());
    CliError::Prompt(_) => "prompt", CliError::Prompt(io::Error::other("x"));
    CliError::NoTerminal(_) => "no_terminal", CliError::NoTerminal("--yes");
    CliError::NotConfirmed => "not_confirmed", CliError::NotConfirmed;
    CliError::Damper(Error::InvalidRequest(_)) => "invalid_request", CliError::Damper(Error::InvalidRequest("x".into()));
    CliError::Damper(Error::InvalidBudget(_)) => "invalid_budget", CliError::Damper(Error::InvalidBudget("x".into()));
    CliError::Damper(Error::NoSuchPermit(_)) => "no_such_permit", CliError::Damper(Error::NoSuchPermit("x".into()));
    CliError::Damper(Error::NoSuchProcess(_)) => "no_such_process", CliError::Damper(Error::NoSuchProcess(1));
    CliError::Damper(Error::UnsupportedSystem) => "unsupported_system", CliError::Damper(Error::UnsupportedSystem);
    CliError::Damper(Error::LedgerBusy) => "ledger_busy", CliError::Damper(Error::LedgerBusy);
    CliError::Damper(Error::LedgerCorrupt { .. }) => "ledger_corrupt", CliError::Damper(Error::LedgerCorrupt { path: "x".into(), detail: "x".into() });
    CliError::Damper(Error::SystemUnreadable { .. }) => "system_unreadable", CliError::Damper(unreadable());
    CliError::Damper(Error::NoHome) => "no_home", CliError::Damper(Error::NoHome);
    CliError::Damper(Error::Unusable { .. }) => "unusable", CliError::Damper(Error::unusable("x", "x"));
}

impl CliError {
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Usage(_)
            | Self::NoTerminal(_)
            | Self::NotConfirmed
            | Self::Damper(
                Error::InvalidRequest(_)
                | Error::InvalidBudget(_)
                | Error::NoSuchPermit(_)
                | Error::NoSuchProcess(_),
            ) => 2,
            Self::Prompt(_) | Self::Damper(_) => 1,
        }
    }
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(detail) => write!(f, "{detail}"),
            Self::Prompt(error) => write!(f, "could not ask on the terminal: {error}"),
            Self::NoTerminal(flag) => write!(f, "there is no terminal to ask on; pass {flag}"),
            Self::NotConfirmed => write!(f, "not confirmed, so no permit was removed"),
            Self::Damper(error) => write!(f, "{error}{}", next_step(error)),
        }
    }
}

/// What to do next, in the words of this command. The library's errors do not say it.
fn next_step(error: &Error) -> &'static str {
    match error {
        Error::NoSuchPermit(_) => "; see the permits with `damper list`",
        Error::LedgerCorrupt { .. } => "; `damper clear` removes every permit",
        Error::LedgerBusy => "; try again",
        Error::InvalidBudget(_) => "; see `damper schema` for the settings",
        _ => "",
    }
}

impl From<Error> for CliError {
    fn from(error: Error) -> Self {
        Self::Damper(error)
    }
}

impl From<io::Error> for CliError {
    fn from(error: io::Error) -> Self {
        Self::Prompt(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_example_returns_its_row_code() {
        for (error, code) in examples() {
            assert_eq!(error.code(), code);
        }
    }

    #[test]
    fn the_listed_codes_are_unique_lower_snake_case_and_are_the_rows() {
        let mut sorted = CODES.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), CODES.len(), "a code appears twice");
        assert_eq!(examples().len(), CODES.len());
        for code in CODES {
            assert!(
                !code.is_empty() && code.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
                "{code}"
            );
        }
    }

    #[test]
    fn a_wrong_request_exits_2_and_an_outside_failure_exits_1() {
        for (error, _) in examples() {
            let expected = match error.code() {
                "usage" | "no_terminal" | "not_confirmed" | "invalid_request"
                | "invalid_budget" | "no_such_permit" | "no_such_process" => 2,
                _ => 1,
            };
            assert_eq!(error.exit_code(), expected, "{}", error.code());
        }
    }

    #[test]
    fn the_command_adds_what_to_do_next() {
        let message = CliError::Damper(Error::NoSuchPermit("abc".into())).to_string();
        assert!(
            message.ends_with("see the permits with `damper list`"),
            "{message}"
        );
    }
}
