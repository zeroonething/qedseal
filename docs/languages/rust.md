# Rust

QEDseal's Rust adapter is built into the `qedseal` binary
(`qedseal adapter rust`). It works for Axum, Actix Web and library crates, and `qedseal init` picks
it when it finds `Cargo.toml`.

## Install

Rust from rustup. Add proptest with `cargo add --dev proptest`. T4 needs Kani (`cargo install --locked kani-verifier && cargo kani setup`). Then, once, in your own terminal:

```sh
qedseal init --agents-md
```

## What each tier runs

- **T0** `cargo check --all-targets` and `cargo clippy --all-targets` (your `[lints]` and clippy config decide what fails).
- **T1** `cargo test`, or `adapterConfig.testCommand`.
- **T2 properties** proptest tests in `src/x.qed.rs`, a module QEDseal includes into `src/x.rs` in its working copy (`#[cfg(any(test, kani))] #[path = ...] mod __qedseal_spec;`), so `use super::*;` reaches private items. QEDseal sets `PROPTEST_RNG_SEED` and `PROPTEST_CASES` and runs just the function's property tests.
- **T2 mutation** QEDseal's mutation engine on the function's own lines, see
  [README.md#mutation-testing](README.md#mutation-testing).
- **T4** Kani. Put a `#[kani::proof]` harness under `#[cfg(kani)]` after a `// qedseal: proof <function>` marker and add `t4=<function>` to the options line. Accepted only when Kani reports every check successful. A failing check is refused, and an unwinding bound is could-not-tell.
- **T5** Dafny translates the model to Rust (Dafny's Rust backend is beta). QEDseal adds the Dafny runtime as a dev-dependency of its working copy and runs a generated test against the translation. See [../dafny.md](../dafny.md).

`adapterConfig` in `qedseal.config.json` can set `testCommand`, `lintCommand`
and `mutationMaxMutants`.

## A spec

The spec for `src/pricing.rs` is `src/pricing.qed.rs`. This one is from
[fixtures/example-rust](../../fixtures/example-rust).

```rust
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
```

`qedseal spec draft --function <name>` writes a placeholder there that fails on
purpose. Replace it with real properties, then a human approves it with
`qedseal spec approve src/pricing.qed.rs`.

## Limits

- T5 covers free functions, not methods.
- Builds in the working copy share a cached target directory under the system temp dir, so only the first run compiles dependencies.
