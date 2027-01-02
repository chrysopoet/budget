//! The budget specification: how much memory and disk every consumer together may hold, and the
//! reserve that only real work may use. Each setting is bytes, or a percentage of what the machine
//! has.

use std::fmt;

use crate::{Error, Reading};

/// A budget setting: a number of bytes, or a percentage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Amount {
    /// This many bytes.
    Bytes(u64),
    /// This percentage, from 0 to 100, of what the setting is measured against.
    Percent(u8),
}

/// The binary units a size may be written in, largest first.
const UNITS: [(&str, u64); 5] = [
    ("TiB", 1 << 40),
    ("GiB", 1 << 30),
    ("MiB", 1 << 20),
    ("KiB", 1 << 10),
    ("B", 1),
];

impl Amount {
    /// Reads an amount: a percentage such as `50%`, or a size in bytes such as `12GiB`, `512MiB` or
    /// `1048576`. Only binary units (`KiB`, `MiB`, `GiB`, `TiB`, or `B`) are accepted, so a size is
    /// never read in the wrong base.
    pub fn parse(text: &str) -> Result<Amount, String> {
        let text = text.trim();
        if let Some(number) = text.strip_suffix('%') {
            return match number.trim().parse::<u8>() {
                Ok(percent) if percent <= 100 => Ok(Amount::Percent(percent)),
                _ => Err(format!("'{text}' is not a percentage from 0% to 100%")),
            };
        }
        let (number, scale) = UNITS
            .iter()
            .find_map(|(unit, scale)| text.strip_suffix(unit).map(|number| (number, *scale)))
            .unwrap_or((text, 1));
        number
            .trim()
            .parse::<u64>()
            .ok()
            .and_then(|n| n.checked_mul(scale))
            .map(Amount::Bytes)
            .ok_or_else(|| {
                format!("'{text}' is not a size: write bytes, or a number with KiB, MiB, GiB or TiB, or a percentage such as 50%")
            })
    }

    /// The bytes this amount is of `whole`.
    fn of(self, whole: u64) -> u64 {
        match self {
            Amount::Bytes(bytes) => bytes,
            Amount::Percent(percent) => {
                u64::try_from(u128::from(whole) * u128::from(percent) / 100).unwrap_or(u64::MAX)
            }
        }
    }
}

impl fmt::Display for Amount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Amount::Percent(percent) => write!(f, "{percent}%"),
            Amount::Bytes(bytes) => {
                let (unit, scale) = UNITS
                    .iter()
                    .find(|(_, scale)| bytes >= *scale && bytes % scale == 0)
                    .copied()
                    .unwrap_or(("B", 1));
                write!(f, "{}{unit}", bytes / scale)
            }
        }
    }
}

/// One budget setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Field {
    /// The memory every consumer together may hold. A percentage is of physical memory.
    Memory,
    /// The part of the memory budget only real work may use. A percentage is of the memory budget.
    MemoryReserve,
    /// The disk every consumer together may hold. A percentage is of the disk free now.
    Disk,
    /// The part of the disk budget only real work may use, and the free disk no permit may take. A
    /// percentage is of the disk budget.
    DiskReserve,
}

impl Field {
    /// Every setting.
    pub const ALL: [Field; 4] = [
        Field::Memory,
        Field::MemoryReserve,
        Field::Disk,
        Field::DiskReserve,
    ];

    /// The setting's key, as a config file writes it: `memory`, `memory_reserve`, `disk` or
    /// `disk_reserve`.
    pub fn key(self) -> &'static str {
        match self {
            Field::Memory => "memory",
            Field::MemoryReserve => "memory_reserve",
            Field::Disk => "disk",
            Field::DiskReserve => "disk_reserve",
        }
    }

    /// The setting of a key, as [`Field::key`] writes it.
    pub fn from_key(key: &str) -> Option<Field> {
        Field::ALL.into_iter().find(|field| field.key() == key)
    }

    /// What a percentage of this setting is of, for people.
    pub fn percent_of(self) -> &'static str {
        match self {
            Field::Memory => "physical memory",
            Field::MemoryReserve => "the memory budget",
            Field::Disk => "the disk free now",
            Field::DiskReserve => "the disk budget",
        }
    }
}

/// The budget as it is set: each setting bytes or a percentage. It becomes bytes against a reading
/// of the machine ([`BudgetSpec::resolve`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BudgetSpec {
    /// The memory budget.
    pub memory: Amount,
    /// The memory reserve.
    pub memory_reserve: Amount,
    /// The disk budget.
    pub disk: Amount,
    /// The disk reserve.
    pub disk_reserve: Amount,
}

impl Default for BudgetSpec {
    /// Half of physical memory, a tenth of the free disk, and a quarter of each as the reserve. The
    /// ADR of the product says why.
    fn default() -> BudgetSpec {
        BudgetSpec {
            memory: Amount::Percent(50),
            memory_reserve: Amount::Percent(25),
            disk: Amount::Percent(10),
            disk_reserve: Amount::Percent(25),
        }
    }
}

impl BudgetSpec {
    /// One setting.
    pub fn get(&self, field: Field) -> Amount {
        match field {
            Field::Memory => self.memory,
            Field::MemoryReserve => self.memory_reserve,
            Field::Disk => self.disk,
            Field::DiskReserve => self.disk_reserve,
        }
    }

    /// Sets one setting.
    pub fn set(&mut self, field: Field, amount: Amount) {
        match field {
            Field::Memory => self.memory = amount,
            Field::MemoryReserve => self.memory_reserve = amount,
            Field::Disk => self.disk = amount,
            Field::DiskReserve => self.disk_reserve = amount,
        }
    }

    /// Sets one setting from its text, as [`Amount::parse`] reads it. `source` names where the text
    /// came from, for the error.
    pub fn set_text(&mut self, field: Field, text: &str, source: &str) -> Result<(), Error> {
        let amount = Amount::parse(text).map_err(|detail| {
            Error::InvalidBudget(format!("{} from {source}: {detail}", field.key()))
        })?;
        self.set(field, amount);
        Ok(())
    }

    /// The budget in bytes on a machine as `reading` finds it. A budget of 0% or 0 bytes, or a reserve
    /// larger than its budget, is refused: it would refuse every request without saying why.
    pub fn resolve(&self, reading: &Reading) -> Result<ResolvedBudget, Error> {
        let memory = self.memory.of(reading.memory_total);
        let disk = self.disk.of(reading.disk_available);
        let budget = ResolvedBudget {
            memory,
            memory_reserve: self.memory_reserve.of(memory),
            disk,
            disk_reserve: self.disk_reserve.of(disk),
        };
        for (field, amount) in [(Field::Memory, self.memory), (Field::Disk, self.disk)] {
            if amount == Amount::Percent(0) || amount == Amount::Bytes(0) {
                return Err(Error::InvalidBudget(format!(
                    "{} is {amount}, so nothing could be admitted",
                    field.key()
                )));
            }
        }
        for (field, reserve, whole) in [
            (Field::MemoryReserve, budget.memory_reserve, memory),
            (Field::DiskReserve, budget.disk_reserve, disk),
        ] {
            if reserve > whole {
                return Err(Error::InvalidBudget(format!(
                    "{} is {}, larger than its budget of {whole} bytes",
                    field.key(),
                    self.get(field)
                )));
            }
        }
        Ok(budget)
    }
}

/// The resolved budget in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedBudget {
    /// Bytes of memory every consumer together may hold.
    pub memory: u64,
    /// Bytes of the memory budget only real work may use.
    pub memory_reserve: u64,
    /// Bytes of disk every consumer together may hold.
    pub disk: u64,
    /// Bytes of the disk budget only real work may use, and of free disk no permit may take.
    pub disk_reserve: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Pressure;

    fn reading() -> Reading {
        Reading {
            memory_total: 24 << 30,
            pressure: Pressure::Normal,
            disk_available: 500 << 30,
            volume: None,
        }
    }

    #[test]
    fn amounts_read_binary_sizes_and_percentages() {
        assert_eq!(Amount::parse("12GiB"), Ok(Amount::Bytes(12 << 30)));
        assert_eq!(Amount::parse("512MiB"), Ok(Amount::Bytes(512 << 20)));
        assert_eq!(Amount::parse("1 KiB"), Ok(Amount::Bytes(1024)));
        assert_eq!(Amount::parse("7"), Ok(Amount::Bytes(7)));
        assert_eq!(Amount::parse("7B"), Ok(Amount::Bytes(7)));
        assert_eq!(Amount::parse("50%"), Ok(Amount::Percent(50)));
        for bad in [
            "12GB",
            "12G",
            "-1",
            "101%",
            "x",
            "",
            "99999999999TiB",
            "1.5GiB",
        ] {
            assert!(Amount::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn an_amount_prints_as_it_is_read() {
        for text in ["12GiB", "512MiB", "1KiB", "7B", "50%", "1536MiB"] {
            assert_eq!(Amount::parse(text).unwrap().to_string(), text);
        }
    }

    #[test]
    fn the_default_budget_is_half_the_memory_and_a_tenth_of_the_free_disk() {
        let budget = BudgetSpec::default().resolve(&reading()).unwrap();
        assert_eq!(budget.memory, 12 << 30);
        assert_eq!(budget.memory_reserve, 3 << 30);
        assert_eq!(budget.disk, 50 << 30);
        assert_eq!(budget.disk_reserve, (50 << 30) / 4);
    }

    #[test]
    fn a_reserve_larger_than_its_budget_or_an_empty_budget_is_refused() {
        let mut spec = BudgetSpec::default();
        spec.set(Field::Memory, Amount::Bytes(1 << 30));
        spec.set(Field::MemoryReserve, Amount::Bytes(2 << 30));
        assert!(matches!(
            spec.resolve(&reading()),
            Err(Error::InvalidBudget(_))
        ));
        let mut spec = BudgetSpec::default();
        spec.set(Field::Disk, Amount::Percent(0));
        assert!(matches!(
            spec.resolve(&reading()),
            Err(Error::InvalidBudget(_))
        ));
    }

    #[test]
    fn a_setting_from_text_names_its_source_when_it_is_wrong() {
        let mut spec = BudgetSpec::default();
        let error = spec
            .set_text(Field::Disk, "lots", "POET_BUDGET_DISK")
            .unwrap_err();
        assert!(
            matches!(&error, Error::InvalidBudget(detail) if detail.contains("POET_BUDGET_DISK"))
        );
        for field in Field::ALL {
            assert_eq!(Field::from_key(field.key()), Some(field));
        }
    }
}
