package shop;

import static org.junit.jupiter.api.Assertions.assertEquals;

import org.junit.jupiter.api.Test;

class PricingTest {
    @Test
    void clampsIntoRange() {
        assertEquals(5, Pricing.clamp(5, 0, 10));
        assertEquals(0, Pricing.clamp(-3, 0, 10));
        assertEquals(10, Pricing.clamp(42, 0, 10));
    }

    @Test
    void discounts() {
        assertEquals(750, Pricing.discount(1000, 25));
        assertEquals(0, Pricing.discount(1000, 150));
    }
}
