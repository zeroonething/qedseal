#include "clamp.hpp"

namespace shop {

int clamp(int x, int lo, int hi) {
    if (x < lo) {
        return lo;
    }
    if (x > hi) {
        return hi;
    }
    return x;
}

int discount(int cents, int percent) {
    const int p = clamp(percent, 0, 100);
    return cents - cents * p / 100;
}

}  // namespace shop
