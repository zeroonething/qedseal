// QEDseal spec for Sources/Shop/Pricing.swift. Each property is a function that
// returns true when it holds, false when it fails, and nil for an input outside
// its precondition; QEDseal generates the inputs (`args=` on the marker) from
// the run's seed. A human approves it with
// `qedseal spec approve Tests/ShopTests/Qed/PricingQedTests.swift`.
@testable import Shop

// qedseal: runs=200
// qedseal: property clamp "the result is within the range" args=int(-10000..10000), int(0..10000), int(-20000..20000)
func qedClampWithinRange(_ lo: Int, _ span: Int, _ x: Int) -> Bool? {
    let hi = lo + span
    let r = Pricing.clamp(x, lo, hi)
    return lo <= r && r <= hi
}

// qedseal: property clamp "values in range are unchanged" args=int(-10000..10000), int(-10000..10000), int(-10000..10000)
func qedClampIdentity(_ lo: Int, _ hi: Int, _ x: Int) -> Bool? {
    guard lo <= x && x <= hi else { return nil }
    return Pricing.clamp(x, lo, hi) == x
}

// qedseal: property clamp "values outside go to the nearest end" args=int(-10000..10000), int(0..10000), int(1..10000)
func qedClampNearestEnd(_ lo: Int, _ span: Int, _ d: Int) -> Bool? {
    let hi = lo + span
    return Pricing.clamp(lo - d, lo, hi) == lo && Pricing.clamp(hi + d, lo, hi) == hi
}
