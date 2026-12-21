#include <iostream>
#include "clamp.hpp"

static int failures = 0;

static void expect_eq(int got, int want, const char *what) {
    if (got != want) {
        std::cout << what << ": got " << got << ", want " << want << "\n";
        ++failures;
    }
}

int main() {
    expect_eq(shop::clamp(5, 0, 10), 5, "clamp(5, 0, 10)");
    expect_eq(shop::clamp(-3, 0, 10), 0, "clamp(-3, 0, 10)");
    expect_eq(shop::clamp(42, 0, 10), 10, "clamp(42, 0, 10)");
    expect_eq(shop::discount(1000, 25), 750, "discount(1000, 25)");
    expect_eq(shop::discount(1000, 150), 0, "discount(1000, 150)");
    return failures == 0 ? 0 : 1;
}
