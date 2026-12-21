//! Pricing rules.

/// `x` limited to the range `lo..=hi` (`lo <= hi`).
pub fn clamp(x: i64, lo: i64, hi: i64) -> i64 {
    if x < lo {
        return lo;
    }
    if x > hi {
        return hi;
    }
    x
}

/// A price in cents after a percentage discount, clamped to 0..=100 percent.
pub fn discount(cents: i64, percent: i64) -> i64 {
    let p = clamp(percent, 0, 100);
    cents - cents * p / 100
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_values_into_range() {
        assert_eq!(clamp(5, 0, 10), 5);
        assert_eq!(clamp(-3, 0, 10), 0);
        assert_eq!(clamp(42, 0, 10), 10);
    }

    #[test]
    fn discounts() {
        assert_eq!(discount(1000, 25), 750);
        assert_eq!(discount(1000, 150), 0);
    }
}
