#include <stdio.h>
#include "clamp.h"

static int failures = 0;

static void expect_eq(int got, int want, const char *what) {
    if (got != want) {
        printf("%s: got %d, want %d\n", what, got, want);
        failures++;
    }
}

int main(void) {
    expect_eq(clamp(5, 0, 10), 5, "clamp(5, 0, 10)");
    expect_eq(clamp(-3, 0, 10), 0, "clamp(-3, 0, 10)");
    expect_eq(clamp(42, 0, 10), 10, "clamp(42, 0, 10)");
    expect_eq(discount(1000, 25), 750, "discount(1000, 25)");
    expect_eq(discount(1000, 150), 0, "discount(1000, 150)");
    return failures == 0 ? 0 : 1;
}
