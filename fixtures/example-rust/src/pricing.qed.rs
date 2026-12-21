//! QEDseal spec for src/pricing.rs. A human approves it with
//! `qedseal spec approve src/pricing.qed.rs`; QEDseal includes it as a module
//! of src/pricing.rs and runs the properties with a fixed seed and run count
//! (PROPTEST_RNG_SEED, PROPTEST_CASES), and the Kani proof as T4.

#[allow(unused_imports)]
use super::*;

// qedseal: runs=200 t4=clamp
#[cfg(test)]
mod properties {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        // qedseal: property clamp "the result is within the range"
        #[test]
        fn within_range(lo in -10_000i64..10_000, span in 0i64..10_000, x in -20_000i64..20_000) {
            let hi = lo + span;
            let r = clamp(x, lo, hi);
            prop_assert!(lo <= r && r <= hi);
        }

        // qedseal: property clamp "values in range are unchanged"
        #[test]
        fn identity_in_range(lo in -10_000i64..10_000, span in 0i64..10_000, k in 0i64..10_000) {
            let hi = lo + span;
            let x = lo + k % (span + 1);
            prop_assert_eq!(clamp(x, lo, hi), x);
        }

        // qedseal: property clamp "values outside go to the nearest end"
        #[test]
        fn nearest_end(lo in -10_000i64..10_000, span in 0i64..10_000, d in 1i64..10_000) {
            let hi = lo + span;
            prop_assert_eq!(clamp(lo - d, lo, hi), lo);
            prop_assert_eq!(clamp(hi + d, lo, hi), hi);
        }
    }
}

// qedseal: proof clamp
#[cfg(kani)]
#[kani::proof]
fn clamp_is_within_range_for_every_input() {
    let (x, lo, hi): (i64, i64, i64) = (kani::any(), kani::any(), kani::any());
    kani::assume(lo <= hi);
    let r = clamp(x, lo, hi);
    assert!(lo <= r && r <= hi);
    assert!(!(lo <= x && x <= hi) || r == x);
}

// qedseal: t5 clamp args=int(-1000..1000), int(-1000..1000), int(-1000..1000) requires=a1 <= a2
