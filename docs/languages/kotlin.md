# Kotlin

QEDseal's Kotlin adapter is built into the `qedseal` binary
(`qedseal adapter kotlin`). It works for Spring Boot, Ktor and plain Gradle or Maven builds, and `qedseal init` picks
it when it finds a Gradle or Maven build with Kotlin sources (`src/main/kotlin`).

## Install

A JDK (21 or newer) with Gradle or Maven. Add `net.jqwik:jqwik` as a test dependency. Then, once, in your own terminal:

```sh
qedseal init --agents-md
```

## What each tier runs

- **T0** The build's test compile, plus detekt or ktlint when the build file mentions them.
- **T1** `gradle -q test` or `mvn -q -B test`, or `adapterConfig.testCommand`.
- **T2 properties** jqwik `@Property` functions in `src/test/kotlin/.../XQedTest.kt`, pinned to the run's seed and run count the same way as Java.
- **T2 mutation** QEDseal's mutation engine on the function's own lines, see
  [README.md#mutation-testing](README.md#mutation-testing).
- **T5** Dafny translates the model to Java, and a generated Kotlin test compares the shipped function with it. See [../dafny.md](../dafny.md).

`adapterConfig` in `qedseal.config.json` can set `testCommand`, `lintCommand`
and `mutationMaxMutants`.

## A spec

The spec for `src/main/kotlin/shop/Pricing.kt` is `src/test/kotlin/shop/PricingQedTest.kt`. This one is from
[fixtures/example-kotlin](../../fixtures/example-kotlin).

```kotlin
package shop

import net.jqwik.api.ForAll
import net.jqwik.api.Property
import net.jqwik.api.constraints.IntRange

/**
 * QEDseal spec for src/main/kotlin/shop/Pricing.kt: jqwik properties a human
 * approves with `qedseal spec approve src/test/kotlin/shop/PricingQedTest.kt`.
 * QEDseal runs them with the run's seed and run count.
 */
class PricingQedTest {
    // qedseal: runs=200
    // qedseal: property clamp "the result is within the range"
    @Property
    fun withinRange(
        @ForAll @IntRange(min = -10000, max = 10000) lo: Int,
        @ForAll @IntRange(min = 0, max = 10000) span: Int,
        @ForAll @IntRange(min = -20000, max = 20000) x: Int,
    ): Boolean {
        val hi = lo + span
        val r = clamp(x, lo, hi)
        return r in lo..hi
    }

    // qedseal: property clamp "values in range are unchanged"
    @Property
    fun identityInRange(
        @ForAll @IntRange(min = -10000, max = 10000) lo: Int,
        @ForAll @IntRange(min = 0, max = 10000) span: Int,
        @ForAll @IntRange(min = 0, max = 10000) k: Int,
    ): Boolean {
        val hi = lo + span
        val x = lo + k % (span + 1)
        return clamp(x, lo, hi) == x
    }

    // qedseal: property clamp "values outside go to the nearest end"
    @Property
    fun nearestEnd(
        @ForAll @IntRange(min = -10000, max = 10000) lo: Int,
        @ForAll @IntRange(min = 0, max = 10000) span: Int,
        @ForAll @IntRange(min = 1, max = 10000) d: Int,
    ): Boolean {
        val hi = lo + span
        return clamp(lo - d, lo, hi) == lo && clamp(hi + d, lo, hi) == hi
    }

    // qedseal: t5 clamp args=int(-1000..1000), int(-1000..1000), int(-1000..1000) requires=a1 <= a2
}
```

`qedseal spec draft --function <name>` writes a placeholder there that fails on
purpose. Replace it with real properties, then a human approves it with
`qedseal spec approve src/test/kotlin/shop/PricingQedTest.kt`.

## Limits

- T5 covers top-level functions and object functions.
- kotest property tests are not read as QEDseal properties yet, use jqwik.
