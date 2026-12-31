//! Typed boundaries for memory and disk quantities.
//!
//! ```compile_fail
//! use poet_budget::units::{Capacity, Reservation, Resident};
//! Capacity(10).shortfall(Resident(5), Reservation(4));
//! ```

/// Budget in bytes.
pub struct Capacity(pub u64);

/// Predicted allocation in bytes.
#[derive(Default)]
pub struct Reservation(pub u64);

/// Observed resident footprint in bytes.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Resident(pub u64);

impl Capacity {
    /// Bytes missing after the new reservation, saturating only the deficit.
    pub fn shortfall(self, held: Reservation, extra: Reservation) -> u64 {
        held.0
            .saturating_sub(self.0)
            .saturating_add(extra.0.saturating_sub(self.0.saturating_sub(held.0)))
    }
}

impl Reservation {
    /// Additional charge beyond this holder's existing reservations.
    pub fn excess(&self, measured: Option<Resident>) -> u64 {
        measured.map_or(0, |resident| resident.0.saturating_sub(self.0))
    }
}

/// Convert whole B, GB or GiB values with explicit, case-sensitive suffixes.
pub fn bytes(value: &str) -> Option<u64> {
    let (digits, scale) = if let Some(n) = value.strip_suffix("GiB") {
        (n, 1_u64 << 30)
    } else if let Some(n) = value.strip_suffix("GB") {
        (n, 1_000_000_000)
    } else {
        (value.strip_suffix('B')?, 1)
    };
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u64>().ok()?.checked_mul(scale)
}

#[test]
fn explicit_boundaries_preserve_the_reservation_floor() {
    use std::time::Duration;
    assert_eq!(bytes("1GB"), Some(1_000_000_000));
    assert_eq!(bytes("1GiB"), Some(1_073_741_824));
    assert_eq!(bytes("1B"), Some(1));
    for input in ["1", "1G", "1gb", "18446744073709551615GB"] {
        assert_eq!(bytes(input), None);
    }
    for (extra, missing) in [(4, 0), (5, 0), (6, 1)] {
        assert_eq!(
            Capacity(10).shortfall(Reservation(5), Reservation(extra)),
            missing
        );
    }
    assert_eq!(Reservation(5).excess(None), 0);
    assert_eq!(Reservation(5).excess(Some(Resident(7))), 2);
    assert_eq!(Duration::from_secs(2), Duration::from_millis(2000));
}
