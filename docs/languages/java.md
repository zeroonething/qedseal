# Java

QEDseal's Java adapter is built into the `qedseal` binary
(`qedseal adapter java`). It works for Spring Boot, Quarkus, Micronaut and plain Maven or Gradle builds, and `qedseal init` picks
it when it finds `pom.xml`, `build.gradle` or `build.gradle.kts`.

## Install

A JDK (21 or newer) with Maven or Gradle (a `gradlew` wrapper is used when present). Add `net.jqwik:jqwik` as a test dependency. Then, once, in your own terminal:

```sh
qedseal init --agents-md
```

## What each tier runs

- **T0** `mvn -q -B -DskipTests test-compile` or `gradle -q testClasses`, plus Checkstyle, SpotBugs, detekt or ktlint when the build file mentions them.
- **T1** `mvn -q -B test` or `gradle -q test`, or `adapterConfig.testCommand`.
- **T2 properties** jqwik `@Property` methods in `src/test/java/.../XQedTest.java`. QEDseal writes the run's seed and run count into each `@Property` of its working copy (`@Property(seed = "42", tries = 200)`) and runs just the function's methods.
- **T2 mutation** QEDseal's mutation engine on the function's own lines, see
  [README.md#mutation-testing](README.md#mutation-testing).
- **T5** Dafny translates the model to Java. QEDseal adds the translation to the test sources of its working copy and runs a generated jqwik `@Example` that compares the shipped static method with the model. See [../dafny.md](../dafny.md).

`adapterConfig` in `qedseal.config.json` can set `testCommand`, `lintCommand`
and `mutationMaxMutants`.

## A spec

The spec for `src/main/java/shop/Pricing.java` is `src/test/java/shop/PricingQedTest.java`. This one is from
[fixtures/example-java](../../fixtures/example-java).

```java
package shop;

import net.jqwik.api.ForAll;
import net.jqwik.api.Property;
import net.jqwik.api.constraints.IntRange;

/**
 * QEDseal spec for src/main/java/shop/Pricing.java: jqwik properties a human
 * approves with {@code qedseal spec approve src/test/java/shop/PricingQedTest.java}.
 * QEDseal runs them with the run's seed and run count.
 */
class PricingQedTest {
    // qedseal: runs=200
    // qedseal: property clamp "the result is within the range"
    @Property
    boolean withinRange(@ForAll @IntRange(min = -10000, max = 10000) int lo,
                        @ForAll @IntRange(min = 0, max = 10000) int span,
                        @ForAll @IntRange(min = -20000, max = 20000) int x) {
        int hi = lo + span;
        int r = Pricing.clamp(x, lo, hi);
        return lo <= r && r <= hi;
    }

    // qedseal: property clamp "values in range are unchanged"
    @Property
    boolean identityInRange(@ForAll @IntRange(min = -10000, max = 10000) int lo,
                            @ForAll @IntRange(min = 0, max = 10000) int span,
                            @ForAll @IntRange(min = 0, max = 10000) int k) {
        int hi = lo + span;
        int x = lo + k % (span + 1);
        return Pricing.clamp(x, lo, hi) == x;
    }

    // qedseal: property clamp "values outside go to the nearest end"
    @Property
    boolean nearestEnd(@ForAll @IntRange(min = -10000, max = 10000) int lo,
                       @ForAll @IntRange(min = 0, max = 10000) int span,
                       @ForAll @IntRange(min = 1, max = 10000) int d) {
        int hi = lo + span;
        return Pricing.clamp(lo - d, lo, hi) == lo && Pricing.clamp(hi + d, lo, hi) == hi;
    }

    // qedseal: t5 clamp args=int(-1000..1000), int(-1000..1000), int(-1000..1000) requires=a1 <= a2
}
```

`qedseal spec draft --function <name>` writes a placeholder there that fails on
purpose. Replace it with real properties, then a human approves it with
`qedseal spec approve src/test/java/shop/PricingQedTest.java`.

## Limits

- T5 covers static methods.
- Every mutant is a Maven or Gradle test run, so mutation testing takes minutes on a big module. Lower `adapterConfig.mutationMaxMutants` or raise `settings.stepTimeoutMs` if it runs out of time.
