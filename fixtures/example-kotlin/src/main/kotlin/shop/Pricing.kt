package shop

/** [x] limited to the range [lo]..[hi] (lo <= hi). */
fun clamp(x: Int, lo: Int, hi: Int): Int {
    if (x < lo) {
        return lo
    }
    if (x > hi) {
        return hi
    }
    return x
}

/** A price in cents after a percentage discount, clamped to 0..100 percent. */
fun discount(cents: Int, percent: Int): Int {
    val p = clamp(percent, 0, 100)
    return cents - cents * p / 100
}
