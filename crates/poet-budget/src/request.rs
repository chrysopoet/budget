//! What a consumer asks for: its name, its class, what it uses now and what the next units cost.

use std::fmt;

use crate::Error;

/// The longest consumer name.
pub const MAX_CONSUMER_LEN: usize = 64;

/// Bytes of memory and of disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct Cost {
    /// Bytes of memory.
    pub memory: u64,
    /// Bytes of disk.
    pub disk: u64,
}

impl Cost {
    pub(crate) fn shortfall(self, extra: Cost, limit: Cost) -> Cost {
        use crate::units::{Capacity, Reservation};
        Cost::new(
            Capacity(limit.memory).shortfall(Reservation(self.memory), Reservation(extra.memory)),
            Capacity(limit.disk).shortfall(Reservation(self.disk), Reservation(extra.disk)),
        )
    }

    /// No memory and no disk.
    pub const ZERO: Cost = Cost { memory: 0, disk: 0 };

    /// A cost of `memory` and `disk` bytes.
    pub fn new(memory: u64, disk: u64) -> Cost {
        Cost { memory, disk }
    }

    /// The sum, or `None` when it does not fit in 64 bits.
    pub fn checked_add(self, other: Cost) -> Option<Cost> {
        Some(Cost {
            memory: self.memory.checked_add(other.memory)?,
            disk: self.disk.checked_add(other.disk)?,
        })
    }

    /// The sum, held at the largest value instead of overflowing.
    pub fn saturating_add(self, other: Cost) -> Cost {
        Cost {
            memory: self.memory.saturating_add(other.memory),
            disk: self.disk.saturating_add(other.disk),
        }
    }

    /// What is left after taking `other`, never below zero.
    pub fn saturating_sub(self, other: Cost) -> Cost {
        Cost {
            memory: self.memory.saturating_sub(other.memory),
            disk: self.disk.saturating_sub(other.disk),
        }
    }

    /// The larger of each part.
    pub fn max(self, other: Cost) -> Cost {
        Cost {
            memory: self.memory.max(other.memory),
            disk: self.disk.max(other.disk),
        }
    }

    /// Whether neither part is larger than the same part of `limit`.
    pub fn fits(self, limit: Cost) -> bool {
        self.memory <= limit.memory && self.disk <= limit.disk
    }
}

/// How much the work matters. Real work comes before speculation: it may use the reserve, and it is
/// told which speculative permits to drop when it does not fit. Speculation never displaces anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Class {
    /// Work that may be wasted, such as a guess run ahead of need. Refused under memory pressure.
    Speculative,
    /// Work someone waits for.
    Real,
}

impl Class {
    /// Every class, lowest first.
    pub const ALL: [Class; 2] = [Class::Speculative, Class::Real];

    /// The class's name: `speculative` or `real`.
    pub fn as_str(self) -> &'static str {
        match self {
            Class::Speculative => "speculative",
            Class::Real => "real",
        }
    }

    /// The class of a name, as [`Class::as_str`] writes it.
    pub fn parse(text: &str) -> Result<Class, Error> {
        Class::ALL
            .into_iter()
            .find(|class| class.as_str() == text)
            .ok_or_else(|| {
                Error::InvalidRequest(format!(
                    "'{text}' is not a class; use 'real' or 'speculative'"
                ))
            })
    }
}

impl fmt::Display for Class {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The name a consumer gives itself: 1 to 64 ASCII letters, digits, `.`, `_` or `-`, starting with a
/// letter or a digit. Permits of the same name are counted together.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Consumer(String);

impl Consumer {
    /// The consumer of a name, if the name is valid.
    pub fn parse(text: &str) -> Result<Consumer, Error> {
        let mut chars = text.chars();
        let first_ok = chars.next().is_some_and(|c| c.is_ascii_alphanumeric());
        let rest_ok = chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
        if first_ok && rest_ok && text.len() <= MAX_CONSUMER_LEN {
            Ok(Consumer(text.to_string()))
        } else {
            Err(Error::InvalidRequest(format!(
                "'{text}' is not a consumer name: 1 to {MAX_CONSUMER_LEN} letters, digits, '.', '_' or '-', starting with a letter or a digit"
            )))
        }
    }

    /// The name.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Consumer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A consumer's request to start more work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// Existing path on the volume the work will write to. Defaults to the system's volume.
    pub write_path: Option<std::path::PathBuf>,
    /// Who asks. Its permits are counted together.
    pub consumer: Consumer,
    /// How much the work matters.
    pub class: Class,
    /// What the consumer uses now, by its own report. When it is more than the consumer's permits
    /// hold, the larger figure is counted, so a consumer that grew past its permits is not counted
    /// short.
    pub now: Cost,
    /// The cost of one more unit of work.
    pub each: Cost,
    /// How many more units the permit is for; at least 1.
    pub units: u32,
}

impl Request {
    /// A request for one unit costing `each`, from a consumer that reports using nothing now.
    pub fn new(consumer: Consumer, class: Class, each: Cost) -> Request {
        Request {
            write_path: None,
            consumer,
            class,
            now: Cost::ZERO,
            each,
            units: 1,
        }
    }

    /// Budget disk against the volume containing this existing path.
    pub fn writing_under(mut self, path: impl Into<std::path::PathBuf>) -> Self {
        self.write_path = Some(path.into());
        self
    }

    /// The same request, for `units` units.
    pub fn units(mut self, units: u32) -> Request {
        self.units = units;
        self
    }

    /// The same request, with the consumer's report of what it uses now.
    pub fn now(mut self, now: Cost) -> Request {
        self.now = now;
        self
    }

    /// What the permit would hold: `units` times `each`.
    pub fn cost(&self) -> Result<Cost, Error> {
        if self.units == 0 {
            return Err(Error::InvalidRequest(
                "a request is for at least one unit".into(),
            ));
        }
        let units = u64::from(self.units);
        match (
            self.each.memory.checked_mul(units),
            self.each.disk.checked_mul(units),
        ) {
            (Some(memory), Some(disk)) => Ok(Cost { memory, disk }),
            _ => Err(Error::InvalidRequest(
                "the cost of the units is too large to count".into(),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consumer_names_are_checked() {
        for good in ["a", "indexer", "build.cache_2", "A-1", &"x".repeat(64)] {
            assert!(Consumer::parse(good).is_ok(), "{good}");
        }
        for bad in ["", "-a", ".a", "a b", "a/b", "é", &"x".repeat(65)] {
            assert!(
                matches!(Consumer::parse(bad), Err(Error::InvalidRequest(_))),
                "{bad}"
            );
        }
    }

    #[test]
    fn classes_parse_their_names_and_real_ranks_above_speculation() {
        for class in Class::ALL {
            assert_eq!(Class::parse(class.as_str()), Ok(class));
        }
        assert!(Class::Real > Class::Speculative);
        assert!(matches!(
            Class::parse("urgent"),
            Err(Error::InvalidRequest(_))
        ));
    }

    #[test]
    fn the_cost_is_units_times_each_and_refuses_zero_units_and_overflow() {
        let consumer = Consumer::parse("a").unwrap();
        let request = Request::new(consumer, Class::Real, Cost::new(3, 5)).units(4);
        assert_eq!(request.cost(), Ok(Cost::new(12, 20)));
        assert!(matches!(
            request.clone().units(0).cost(),
            Err(Error::InvalidRequest(_))
        ));
        let huge = Request {
            each: Cost::new(u64::MAX, 0),
            units: 2,
            ..request
        };
        assert!(matches!(huge.cost(), Err(Error::InvalidRequest(_))));
    }
}
