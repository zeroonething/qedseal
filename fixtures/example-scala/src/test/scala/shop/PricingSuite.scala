package shop

class PricingSuite extends munit.FunSuite {
  test("clamps into range") {
    assertEquals(Pricing.clamp(5, 0, 10), 5)
    assertEquals(Pricing.clamp(-3, 0, 10), 0)
    assertEquals(Pricing.clamp(42, 0, 10), 10)
  }

  test("discounts") {
    assertEquals(Pricing.discount(1000, 25), 750)
    assertEquals(Pricing.discount(1000, 150), 0)
  }
}
