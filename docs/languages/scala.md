# Scala

QEDseal's Scala adapter is built into the `qedseal` binary
(`qedseal adapter scala`). It works for Play, Pekko and sbt builds, and `qedseal init` picks
it when it finds `build.sbt`.

## Install

A JDK (17 or newer) and sbt, with ScalaCheck as a test dependency. Then, once, in your own terminal:

```sh
qedseal init --agents-md
```

## What each tier runs

- **T0** `sbt Test/compile`, plus scalafmt or scalafix when `project/plugins.sbt` has them.
- **T1** `sbt test`, or `adapterConfig.testCommand`.
- **T2 properties** A ScalaCheck `Properties` object in `src/test/scala/.../XQedSpec.scala`. QEDseal passes the run's seed and run count in `QEDSEAL_SEED` and `QEDSEAL_NUM_RUNS`, which the spec reads in `overrideParameters`. Work in the working copy goes through one sbt server, so each mutant costs a compile and a test run, not an sbt start.
- **T2 mutation** QEDseal's mutation engine on the function's own lines, see
  [README.md#mutation-testing](README.md#mutation-testing).
- **T5** Dafny translates the model to Java, and a generated Scala program compares the shipped method with it. See [../dafny.md](../dafny.md).

`adapterConfig` in `qedseal.config.json` can set `testCommand`, `lintCommand`
and `mutationMaxMutants`.

## A spec

The spec for `src/main/scala/shop/Pricing.scala` is `src/test/scala/shop/PricingQedSpec.scala`. This one is from
[fixtures/example-scala](../../fixtures/example-scala).

```scala
package shop

import org.scalacheck.{Gen, Prop, Properties, Test}
import org.scalacheck.Prop.forAll
import org.scalacheck.rng.Seed

/** QEDseal spec for src/main/scala/shop/Pricing.scala: ScalaCheck properties a
  * human approves with `qedseal spec approve src/test/scala/shop/PricingQedSpec.scala`.
  * QEDseal passes the run's seed and run count in QEDSEAL_SEED and QEDSEAL_NUM_RUNS.
  */
object PricingQedSpec extends Properties("Pricing") {
  override def overrideParameters(p: Test.Parameters): Test.Parameters =
    p.withMinSuccessfulTests(sys.env.get("QEDSEAL_NUM_RUNS").map(_.toInt).getOrElse(100))
      .withInitialSeed(sys.env.get("QEDSEAL_SEED").map(s => Seed(s.toLong)))

  private val lo = Gen.choose(-10000, 10000)
  private val span = Gen.choose(0, 10000)

  // qedseal: runs=200
  // qedseal: property clamp "the result is within the range"
  property("within range") = forAll(lo, span, Gen.choose(-20000, 20000)) { (lo, span, x) =>
    val hi = lo + span
    val r = Pricing.clamp(x, lo, hi)
    lo <= r && r <= hi
  }

  // qedseal: property clamp "values in range are unchanged"
  property("identity in range") = forAll(lo, span, Gen.choose(0, 10000)) { (lo, span, k) =>
    val hi = lo + span
    val x = lo + k % (span + 1)
    Pricing.clamp(x, lo, hi) == x
  }

  // qedseal: property clamp "values outside go to the nearest end"
  property("nearest end") = forAll(lo, span, Gen.choose(1, 10000)) { (lo, span, d) =>
    val hi = lo + span
    Pricing.clamp(lo - d, lo, hi) == lo && Pricing.clamp(hi + d, lo, hi) == hi
  }

  // qedseal: t5 clamp args=int(-1000..1000), int(-1000..1000), int(-1000..1000) requires=a1 <= a2
}
```

`qedseal spec draft --function <name>` writes a placeholder there that fails on
purpose. Replace it with real properties, then a human approves it with
`qedseal spec approve src/test/scala/shop/PricingQedSpec.scala`.

## Limits

- QEDseal runs the whole spec object for each function, so keep one function's properties per spec object.
