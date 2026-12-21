/// The pricing rules QEDseal checks in this fixture.
public enum Pricing {
    /// `x` limited to the range `lo...hi` (`lo <= hi`).
    public static func clamp(_ x: Int, _ lo: Int, _ hi: Int) -> Int {
        if x < lo {
            return lo
        }
        if x > hi {
            return hi
        }
        return x
    }

    /// A price in cents after a percentage discount, clamped to 0...100 percent.
    public static func discount(_ cents: Int, _ percent: Int) -> Int {
        let p = clamp(percent, 0, 100)
        return cents - cents * p / 100
    }
}
