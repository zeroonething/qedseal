// QEDseal spec for lib/pricing.dart. Each property is a function that returns
// true when it holds, false when it fails, and null for an input outside its
// precondition; QEDseal generates the inputs (`args=` on the marker) from the
// run's seed. A human approves it with
// `qedseal spec approve test/qed/lib/pricing.qed.dart`.
import 'package:shop/pricing.dart';

// qedseal: runs=200
// qedseal: property clamp "the result is within the range" args=int(-10000..10000), int(0..10000), int(-20000..20000)
bool? qedClampWithinRange(int lo, int span, int x) {
  final hi = lo + span;
  final r = clamp(x, lo, hi);
  return lo <= r && r <= hi;
}

// qedseal: property clamp "values in range are unchanged" args=int(-10000..10000), int(-10000..10000), int(-10000..10000)
bool? qedClampIdentity(int lo, int hi, int x) {
  if (!(lo <= x && x <= hi)) return null;
  return clamp(x, lo, hi) == x;
}

// qedseal: property clamp "values outside go to the nearest end" args=int(-10000..10000), int(0..10000), int(1..10000)
bool? qedClampNearestEnd(int lo, int span, int d) {
  final hi = lo + span;
  return clamp(lo - d, lo, hi) == lo && clamp(hi + d, lo, hi) == hi;
}
