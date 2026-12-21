// QEDseal T5 model of `Clamp` in src/Shop/Pricing.cs. Dafny proves this function
// meets its contract (the requires and ensures clauses); QEDseal then checks
// that the shipped `Clamp` returns the same results on the arguments the spec
// generates (the spec's `qedseal: t5` marker). Integers here are unbounded, so the
// model covers the integer inputs the shipped function is tested on.

function Clamp(x: int, lo: int, hi: int): int
  requires lo <= hi
  ensures lo <= Clamp(x, lo, hi) <= hi
  ensures lo <= x <= hi ==> Clamp(x, lo, hi) == x
  ensures x < lo ==> Clamp(x, lo, hi) == lo
  ensures x > hi ==> Clamp(x, lo, hi) == hi
{
  if x < lo then lo else if x > hi then hi else x
}
