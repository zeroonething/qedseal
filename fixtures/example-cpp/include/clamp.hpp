#pragma once

namespace shop {

// x limited to the range lo..hi (lo <= hi).
int clamp(int x, int lo, int hi);

// A price in cents after a percentage discount, clamped to 0..100 percent.
int discount(int cents, int percent);

}  // namespace shop
