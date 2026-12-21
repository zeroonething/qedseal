# C

QEDseal's C adapter is built into the `qedseal` binary
(`qedseal adapter c`). It works for CMake and Make projects, and `qedseal init` picks
it when it finds `CMakeLists.txt` or `Makefile`.

## Install

A C compiler and CMake (or Make). T4 needs CBMC. Then, once, in your own terminal:

```sh
qedseal init --agents-md
```

## What each tier runs

- **T0** The CMake configure and build into `.qedseal/cache/cmake` (or `make`), plus clang-tidy when a `.clang-tidy` exists.
- **T1** `ctest` after the build (or `make test`), or `adapterConfig.testCommand`.
- **T2 properties** QEDseal's property runner. Property functions in `src/x.qed.c` return 1 when the property holds, 0 when it fails and -1 for an input outside the precondition. QEDseal compiles them with the function's source and a generated `main`.
- **T2 mutation** QEDseal's mutation engine on the function's own lines, see
  [README.md#mutation-testing](README.md#mutation-testing).
- **T4** CBMC. Put a harness under `#ifdef __CPROVER__` after a `// qedseal: proof <function>` marker, using `nondet_int()` and `__CPROVER_assume`, and add `t4=<function>`. QEDseal runs `cbmc` with bounds, pointer and division checks and unwinding assertions. A failed assertion is refused and an unwinding bound is could-not-tell.

`adapterConfig` in `qedseal.config.json` can set `testCommand`, `lintCommand`
and `mutationMaxMutants`.

## A spec

The spec for `src/clamp.c` is `src/clamp.qed.c`. This one is from
[fixtures/example-c](../../fixtures/example-c).

```c
/*
 * QEDseal spec for src/clamp.c. Each property is a function that returns 1
 * when it holds, 0 when it fails and -1 for an input outside its
 * precondition; QEDseal generates the inputs (`args=` on the marker) from the
 * run's seed. The proof is a CBMC harness (T4) that checks every input. A
 * human approves it with `qedseal spec approve src/clamp.qed.c`.
 */
#include "clamp.h"

// qedseal: runs=200 t4=clamp
// qedseal: property clamp "the result is within the range" args=int(-10000..10000), int(0..10000), int(-20000..20000)
int qed_clamp_within_range(int lo, int span, int x) {
    int hi = lo + span;
    int r = clamp(x, lo, hi);
    return lo <= r && r <= hi;
}

// qedseal: property clamp "values in range are unchanged" args=int(-10000..10000), int(-10000..10000), int(-10000..10000)
int qed_clamp_identity(int lo, int hi, int x) {
    if (!(lo <= x && x <= hi)) {
        return -1;
    }
    return clamp(x, lo, hi) == x;
}

// qedseal: property clamp "values outside go to the nearest end" args=int(-10000..10000), int(0..10000), int(1..10000)
int qed_clamp_nearest_end(int lo, int span, int d) {
    int hi = lo + span;
    return clamp(lo - d, lo, hi) == lo && clamp(hi + d, lo, hi) == hi;
}

// qedseal: proof clamp
#ifdef __CPROVER__
int nondet_int(void);

void qed_proof_clamp(void) {
    int x = nondet_int();
    int lo = nondet_int();
    int hi = nondet_int();
    __CPROVER_assume(lo <= hi);
    int r = clamp(x, lo, hi);
    __CPROVER_assert(lo <= r && r <= hi, "the result is within the range");
    __CPROVER_assert(!(lo <= x && x <= hi) || r == x, "values in range are unchanged");
}
#endif
```

`qedseal spec draft --function <name>` writes a placeholder there that fails on
purpose. Replace it with real properties, then a human approves it with
`qedseal spec approve src/clamp.qed.c`.

## Limits

- Dafny's C++ backend has no unbounded integers, so there is no T5.
- The runner compiles the function's own file and links the static libraries your build makes. If a function needs code that is only in an executable, the properties are could-not-tell.
- The build commands use `sh`, so on Windows run QEDseal from Git Bash or WSL.
