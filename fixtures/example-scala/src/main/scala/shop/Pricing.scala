package shop

/** The pricing rules QEDseal checks in this fixture. */
object Pricing {

  /** x limited to the range lo..hi (lo <= hi). */
  def clamp(x: Int, lo: Int, hi: Int): Int = {
    if (x < lo) {
      return lo
    }
    if (x > hi) {
      return hi
    }
    x
  }

  /** A price in cents after a percentage discount, clamped to 0..100 percent. */
  def discount(cents: Int, percent: Int): Int = {
    val p = clamp(percent, 0, 100)
    cents - cents * p / 100
  }
}
