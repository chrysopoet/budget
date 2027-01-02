//! Offline placement of interchangeable units on independent devices.
//! Produces no permits. The caller must still check live admission.
use std::ops::Range;

/// Per-device inputs for one workload and calibration profile.
#[derive(Clone, Copy, Debug)]
pub struct Device {
    /// Per-device local unit bound. Use zero for a lost device or unknown capacity.
    pub max_units: u64,
    /// Compute time per unit in nanoseconds. Zero is uncalibrated.
    pub compute_ns: Option<u64>,
    /// Transfer time per unit in nanoseconds. Zero means no transfer.
    pub transfer_ns: Option<u64>,
}

impl Device {
    fn cost(&self) -> Option<u64> {
        self.compute_ns
            .filter(|&t| t > 0)?
            .checked_add(self.transfer_ns?)
    }

    fn by(&self, deadline: u128) -> u64 {
        let Some(cost) = self.cost() else { return 0 };
        let units = deadline / u128::from(cost);
        units.min(u128::from(self.max_units)) as u64
    }
}

/// Strategies for an offline comparison.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    /// Divide as evenly as local limits allow without moving a whole share.
    Equal,
    /// Minimize completion time under a constant per-unit cost including transfers.
    Weighted,
    /// Use the first available device that can hold the entire range.
    Single,
}

/// Return one contiguous range per input in order. Supply only uncommitted
/// work after a loss and quiesce the previous assignment before retrying.
/// Missing rates exclude a device from weighted placement. If calibrated
/// capacity falls short, try a single device without predicting a duration.
pub fn plan(work: Range<u64>, devices: &[Device], policy: Policy) -> Option<Vec<Range<u64>>> {
    let count = work.end.checked_sub(work.start)?;
    let shares = match policy {
        Policy::Equal => equal(count, devices)?,
        Policy::Weighted => weighted(count, devices).or_else(|| single(count, devices))?,
        Policy::Single => single(count, devices)?,
    };
    let mut next = work.start;
    let mut ranges = Vec::with_capacity(devices.len());
    for (device, units) in devices.iter().zip(shares) {
        if units > device.max_units {
            return None;
        }
        let end = next.checked_add(units)?;
        ranges.push(next..end);
        next = end;
    }
    (next == work.end).then_some(ranges)
}

fn single(count: u64, devices: &[Device]) -> Option<Vec<u64>> {
    let mut shares = vec![0; devices.len()];
    if count > 0 {
        shares[devices.iter().position(|d| d.max_units >= count)?] = count;
    }
    Some(shares)
}

fn equal(count: u64, devices: &[Device]) -> Option<Vec<u64>> {
    let active = devices.iter().filter(|d| d.max_units > 0).count() as u64;
    if active == 0 {
        return single(count, devices);
    }
    let base = count / active;
    let mut extra = count % active;
    let mut shares = Vec::with_capacity(devices.len());
    for d in devices {
        let mut units = if d.max_units == 0 { 0 } else { base };
        if extra > 0 && units < d.max_units {
            units += 1;
            extra -= 1;
        }
        shares.push(units);
    }
    (extra == 0).then_some(shares)
}

fn weighted(count: u64, devices: &[Device]) -> Option<Vec<u64>> {
    // At a given deadline each device can complete an integer number of units.
    // The total is monotone, so find the earliest feasible deadline.
    let fits = |time| {
        devices
            .iter()
            .fold(count, |left, d| left.saturating_sub(d.by(time)))
            == 0
    };
    let mut high = u128::from(count) * u128::from(u64::MAX);
    if !fits(high) {
        return None;
    }
    let mut low = 0;
    while low < high {
        let mid = low + (high - low) / 2;
        if fits(mid) {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    let mut left = count;
    Some(
        devices
            .iter()
            .map(|d| {
                let units = left.min(d.by(low));
                left -= units;
                units
            })
            .collect(),
    )
}
