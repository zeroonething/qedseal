package shop;

import net.jqwik.api.ForAll;
import net.jqwik.api.Property;
import net.jqwik.api.constraints.IntRange;

/**
 * QEDseal spec for src/main/java/shop/Pricing.java: jqwik properties a human
 * approves with {@code qedseal spec approve src/test/java/shop/PricingQedTest.java}.
 * QEDseal runs them with the run's seed and run count.
 */
class PricingQedTest {
    // qedseal: runs=200
    // qedseal: property clamp "the result is within the range"
    @Property
    boolean withinRange(@ForAll @IntRange(min = -10000, max = 10000) int lo,
                        @ForAll @IntRange(min = 0, max = 10000) int span,
                        @ForAll @IntRange(min = -20000, max = 20000) int x) {
        int hi = lo + span;
        int r = Pricing.clamp(x, lo, hi);
        return lo <= r && r <= hi;
    }

    // qedseal: property clamp "values in range are unchanged"
    @Property
    boolean identityInRange(@ForAll @IntRange(min = -10000, max = 10000) int lo,
                            @ForAll @IntRange(min = 0, max = 10000) int span,
                            @ForAll @IntRange(min = 0, max = 10000) int k) {
        int hi = lo + span;
        int x = lo + k % (span + 1);
        return Pricing.clamp(x, lo, hi) == x;
    }

    // qedseal: property clamp "values outside go to the nearest end"
    @Property
    boolean nearestEnd(@ForAll @IntRange(min = -10000, max = 10000) int lo,
                       @ForAll @IntRange(min = 0, max = 10000) int span,
                       @ForAll @IntRange(min = 1, max = 10000) int d) {
        int hi = lo + span;
        return Pricing.clamp(lo - d, lo, hi) == lo && Pricing.clamp(hi + d, lo, hi) == hi;
    }

    // qedseal: t5 clamp args=int(-1000..1000), int(-1000..1000), int(-1000..1000) requires=a1 <= a2
}
