# C++

QEDseal's C++ adapter is built into the `qedseal` binary
(`qedseal adapter cpp`). It works for CMake and Make projects, and `qedseal init` picks
it when it finds `CMakeLists.txt` or `Makefile` with C++ sources.

## Install

A C++17 compiler and CMake (or Make). Then, once, in your own terminal:

```sh
qedseal init --agents-md
```

## What each tier runs

- **T0** The CMake build into `.qedseal/cache/cmake`, plus clang-tidy when configured.
- **T1** `ctest` after the build, or `adapterConfig.testCommand`.
- **T2 properties** QEDseal's property runner, compiled with `c++ -std=c++17`, the same way as C.
- **T2 mutation** QEDseal's mutation engine on the function's own lines, see
  [README.md#mutation-testing](README.md#mutation-testing).

`adapterConfig` in `qedseal.config.json` can set `testCommand`, `lintCommand`
and `mutationMaxMutants`.

## A spec

The spec for `src/clamp.cpp` is `src/clamp.qed.cpp`. This one is from
[fixtures/example-cpp](../../fixtures/example-cpp).

```cpp
// QEDseal spec for src/clamp.cpp. Each property is a function that returns 1
// when it holds, 0 when it fails and -1 for an input outside its
// precondition; QEDseal generates the inputs (`args=` on the marker) from the
// run's seed. A human approves it with `qedseal spec approve src/clamp.qed.cpp`.
#include "clamp.hpp"

// qedseal: runs=200
// qedseal: property clamp "the result is within the range" args=int(-10000..10000), int(0..10000), int(-20000..20000)
int qed_clamp_within_range(int lo, int span, int x) {
    const int hi = lo + span;
    const int r = shop::clamp(x, lo, hi);
    return lo <= r && r <= hi;
}

// qedseal: property clamp "values in range are unchanged" args=int(-10000..10000), int(-10000..10000), int(-10000..10000)
int qed_clamp_identity(int lo, int hi, int x) {
    if (!(lo <= x && x <= hi)) {
        return -1;
    }
    return shop::clamp(x, lo, hi) == x;
}

// qedseal: property clamp "values outside go to the nearest end" args=int(-10000..10000), int(0..10000), int(1..10000)
int qed_clamp_nearest_end(int lo, int span, int d) {
    const int hi = lo + span;
    return shop::clamp(lo - d, lo, hi) == lo && shop::clamp(hi + d, lo, hi) == hi;
}
```

`qedseal spec draft --function <name>` writes a placeholder there that fails on
purpose. Replace it with real properties, then a human approves it with
`qedseal spec approve src/clamp.qed.cpp`.

## Limits

- No T4 or T5 for C++ yet.
- The build commands use `sh`, so on Windows run QEDseal from Git Bash or WSL.
