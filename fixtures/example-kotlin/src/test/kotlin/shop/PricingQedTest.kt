package shop

import net.jqwik.api.ForAll
import net.jqwik.api.Property
import net.jqwik.api.constraints.IntRange

/**
 * QEDseal spec for src/main/kotlin/shop/Pricing.kt: jqwik properties a human
 * approves with `qedseal spec approve src/test/kotlin/shop/PricingQedTest.kt`.
 * QEDseal runs them with the run's seed and run count.
 */
class PricingQedTest {
    // qedseal: runs=200
    // qedseal: property clamp "the result is within the range"
    @Property
    fun withinRange(
        @ForAll @IntRange(min = -10000, max = 10000) lo: Int,
        @ForAll @IntRange(min = 0, max = 10000) span: Int,
        @ForAll @IntRange(min = -20000, max = 20000) x: Int,
    ): Boolean {
        val hi = lo + span
        val r = clamp(x, lo, hi)
        return r in lo..hi
    }

    // qedseal: property clamp "values in range are unchanged"
    @Property
    fun identityInRange(
        @ForAll @IntRange(min = -10000, max = 10000) lo: Int,
        @ForAll @IntRange(min = 0, max = 10000) span: Int,
        @ForAll @IntRange(min = 0, max = 10000) k: Int,
    ): Boolean {
        val hi = lo + span
        val x = lo + k % (span + 1)
        return clamp(x, lo, hi) == x
    }

    // qedseal: property clamp "values outside go to the nearest end"
    @Property
    fun nearestEnd(
        @ForAll @IntRange(min = -10000, max = 10000) lo: Int,
        @ForAll @IntRange(min = 0, max = 10000) span: Int,
        @ForAll @IntRange(min = 1, max = 10000) d: Int,
    ): Boolean {
        val hi = lo + span
        return clamp(lo - d, lo, hi) == lo && clamp(hi + d, lo, hi) == hi
    }

    // qedseal: t5 clamp args=int(-1000..1000), int(-1000..1000), int(-1000..1000) requires=a1 <= a2
}
