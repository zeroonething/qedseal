package shop;

/** The pricing rules QEDseal checks in this fixture. */
public final class Pricing {
    private Pricing() {}

    /** {@code x} limited to the range {@code lo..hi} ({@code lo <= hi}). */
    public static int clamp(int x, int lo, int hi) {
        if (x < lo) {
            return lo;
        }
        if (x > hi) {
            return hi;
        }
        return x;
    }

    /** A price in cents after a percentage discount, clamped to 0..100 percent. */
    public static int discount(int cents, int percent) {
        int p = clamp(percent, 0, 100);
        return cents - cents * p / 100;
    }
}
