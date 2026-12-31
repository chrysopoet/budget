//! The budget settings: the default, then `config.toml`, then the environment, then what the caller
//! gives. A later source wins.

use std::fs;
use std::io;

use poet_budget::{Amount, BudgetSpec, Error, Field};

use crate::Place;

/// The config file's name in `poet-budget`'s folder.
pub const CONFIG_FILE: &str = "config.toml";

/// The start of every environment variable `poet-budget` reads, as in `POET_BUDGET_MEMORY`.
pub const ENV_PREFIX: &str = "POET_BUDGET_";

/// The budget: the default, then the config file of `place`, then the variables
/// `POET_BUDGET_MEMORY`, `POET_BUDGET_MEMORY_RESERVE`, `POET_BUDGET_DISK` and
/// `POET_BUDGET_DISK_RESERVE`, then `overrides`. Each override is a setting, its text, and where it
/// came from, for the error when it is wrong.
pub fn read_budget(place: &Place, overrides: &[(Field, &str, &str)]) -> Result<BudgetSpec, Error> {
    read_budget_with(place, overrides, |name| std::env::var(name).ok())
}

/// [`read_budget`], with the environment read through `env`.
pub fn read_budget_with(
    place: &Place,
    overrides: &[(Field, &str, &str)],
    env: impl Fn(&str) -> Option<String>,
) -> Result<BudgetSpec, Error> {
    let mut spec = BudgetSpec::default();
    let path = place.config();
    match fs::read_to_string(&path) {
        Ok(text) => apply_config(&mut spec, &text, &path.display().to_string())?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(Error::unusable(path.display(), e)),
    }
    for field in Field::ALL {
        let name = format!("{ENV_PREFIX}{}", field.key().to_ascii_uppercase());
        if let Some(text) = env(&name) {
            spec.set_text(field, &text, &name)?;
        }
    }
    for &(field, text, source) in overrides {
        spec.set_text(field, text, source)?;
    }
    Ok(spec)
}

/// Reads a config file's settings into `spec`. A key that is not a setting is refused, so a typing
/// error is not silently ignored.
fn apply_config(spec: &mut BudgetSpec, text: &str, source: &str) -> Result<(), Error> {
    let table: toml::Table = text
        .parse()
        .map_err(|e: toml::de::Error| Error::InvalidBudget(format!("{source}: {}", e.message())))?;
    for (key, value) in &table {
        let field = Field::from_key(key).ok_or_else(|| {
            let keys: Vec<&str> = Field::ALL.iter().map(|f| f.key()).collect();
            Error::InvalidBudget(format!(
                "{source}: '{key}' is not a setting; the settings are {}",
                keys.join(", ")
            ))
        })?;
        match value {
            toml::Value::String(text) => spec.set_text(field, text, source)?,
            toml::Value::Integer(bytes) if *bytes >= 0 => {
                spec.set(field, Amount::Bytes(*bytes as u64))
            }
            _ => {
                return Err(Error::InvalidBudget(format!(
                    "{source}: {key} must be a size such as \"12GiB\", a percentage such as \"50%\", or a number of bytes"
                )))
            }
        }
    }
    Ok(())
}
