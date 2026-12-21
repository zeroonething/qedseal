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
