package shop

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Test

class PricingTest {
    @Test
    fun clampsIntoRange() {
        assertEquals(5, clamp(5, 0, 10))
        assertEquals(0, clamp(-3, 0, 10))
        assertEquals(10, clamp(42, 0, 10))
    }

    @Test
    fun discounts() {
        assertEquals(750, discount(1000, 25))
        assertEquals(0, discount(1000, 150))
    }
}
