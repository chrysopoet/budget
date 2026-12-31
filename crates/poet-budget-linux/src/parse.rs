use poet_budget::{Pressure, ProcessInfo};

pub(crate) fn pressure(text: &str) -> Option<Pressure> {
    let value = |kind: &str| {
        let line = text.lines().find(|line| line.starts_with(kind))?;
        let avg = line
            .split_whitespace()
            .find_map(|s| s.strip_prefix("avg10="))?;
        let n = avg.parse::<f64>().ok()?;
        (0.0..=100.0).contains(&n).then_some(n)
    };
    let some = value("some ")?;
    let full = value("full ")?;
    if full > some {
        return None;
    }
    Some(if full >= 25.0 {
        Pressure::Critical
    } else if some >= 10.0 {
        Pressure::Warn
    } else {
        Pressure::Normal
    })
}

// The command in parentheses may itself contain spaces, closing parentheses,
// newlines or non-UTF-8 bytes. The fixed tail starts at field 3.
pub(crate) fn process(bytes: &[u8], boot: u64, ticks: u64, page: u64) -> Option<ProcessInfo> {
    let end = bytes.iter().rposition(|b| *b == b')')?;
    let tail = std::str::from_utf8(&bytes[end + 1..]).ok()?;
    let mut fields = tail.split_whitespace();
    let start = fields.nth(19)?.parse::<u64>().ok()?;
    let rss = fields.nth(1)?.parse::<u64>().ok()?;
    let micros = (u128::from(start) * 1_000_000).checked_div(u128::from(ticks))?;
    Some(ProcessInfo {
        started: boot
            .checked_mul(1_000_000)?
            .checked_add(u64::try_from(micros).ok()?)?,
        footprint: Some(rss.checked_mul(page)?),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thresholds_apply_to_the_ten_second_window() {
        let level =
            |s: &str, f: &str| pressure(&format!("some avg10={s} avg60=95\nfull avg10={f}"));
        assert_eq!(level("9.99", "2"), Some(Pressure::Normal));
        assert_eq!(level("10", "0"), Some(Pressure::Warn));
        assert_eq!(level("80", "24.99"), Some(Pressure::Warn));
        assert_eq!(level("25", "25"), Some(Pressure::Critical));
        assert_eq!(level("NaN", "1"), None);
        assert_eq!(level("1", "2"), None);
        assert_eq!(pressure("some avg10=0"), None);
    }

    #[test]
    fn process_identity_uses_ticks_and_last_parenthesis() {
        let stat = b"11 (a) b\xff) R 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 153 23 7";
        let info = process(stat, 100, 100, 4096).unwrap();
        assert_eq!(info.started, 101_530_000);
        assert_eq!(info.footprint, Some(7 * 4096));
        assert_eq!(process(b"11 (short) R", 0, 100, 4096), None);
        assert_eq!(process(stat, 100, 0, 4096), None);
    }
}
