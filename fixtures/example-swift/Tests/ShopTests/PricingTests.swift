import Testing
@testable import Shop

@Suite struct PricingTests {
    @Test func clampsIntoRange() {
        #expect(Pricing.clamp(5, 0, 10) == 5)
        #expect(Pricing.clamp(-3, 0, 10) == 0)
        #expect(Pricing.clamp(42, 0, 10) == 10)
    }

    @Test func discounts() {
        #expect(Pricing.discount(1000, 25) == 750)
        #expect(Pricing.discount(1000, 150) == 0)
    }
}
