// QEDseal T5 model of `clamp` in src/main/scala/shop/Pricing.scala. Dafny proves this function
// meets its contract (the requires and ensures clauses); QEDseal then checks
// that the shipped `clamp` returns the same results on the arguments the spec
// generates (the spec's `qedseal: t5` marker). Integers here are unbounded, so the
// model covers the integer inputs the shipped function is tested on.

function clamp(x: int, lo: int, hi: int): int
  requires lo <= hi
  ensures lo <= clamp(x, lo, hi) <= hi
  ensures lo <= x <= hi ==> clamp(x, lo, hi) == x
  ensures x < lo ==> clamp(x, lo, hi) == lo
  ensures x > hi ==> clamp(x, lo, hi) == hi
{
  if x < lo then lo else if x > hi then hi else x
}
