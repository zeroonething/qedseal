/// `x` limited to the range `lo..hi` (`lo <= hi`).
int clamp(int x, int lo, int hi) {
  if (x < lo) {
    return lo;
  }
  if (x > hi) {
    return hi;
  }
  return x;
}

/// A price in cents after a percentage discount, clamped to 0..100 percent.
int discount(int cents, int percent) {
  final p = clamp(percent, 0, 100);
  return cents - cents * p ~/ 100;
}
