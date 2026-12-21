# Swift

QEDseal's Swift adapter is built into the `qedseal` binary
(`qedseal adapter swift`). It works for Vapor and SwiftPM packages, and `qedseal init` picks
it when it finds `Package.swift`.

## Install

Swift 5.9 or newer. On a Mac with only the Command Line Tools, install a full toolchain (Xcode, or swiftly) so `swift test` has XCTest and Swift Testing. Then, once, in your own terminal:

```sh
qedseal init --agents-md
```

## What each tier runs

- **T0** `swift build --build-tests`, plus SwiftLint when a `.swiftlint.yml` exists.
- **T1** `swift test`, or `adapterConfig.testCommand`.
- **T2 properties** QEDseal's property runner. Property functions in `Tests/<Target>Tests/Qed/XQedTests.swift` return `Bool?`, and QEDseal runs them through a generated Swift Testing suite.
- **T2 mutation** QEDseal's mutation engine on the function's own lines, see
  [README.md#mutation-testing](README.md#mutation-testing).

`adapterConfig` in `qedseal.config.json` can set `testCommand`, `lintCommand`
and `mutationMaxMutants`.

## A spec

The spec for `Sources/Shop/Pricing.swift` is `Tests/ShopTests/Qed/PricingQedTests.swift`. This one is from
[fixtures/example-swift](../../fixtures/example-swift).

```swift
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
```

`qedseal spec draft --function <name>` writes a placeholder there that fails on
purpose. Replace it with real properties, then a human approves it with
`qedseal spec approve Tests/ShopTests/Qed/PricingQedTests.swift`.

## Limits

- Dafny cannot translate to Swift, so there is no T5.
