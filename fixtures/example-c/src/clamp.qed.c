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
