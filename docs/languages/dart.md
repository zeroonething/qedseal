# Dart

QEDseal's Dart adapter is built into the `qedseal` binary
(`qedseal adapter dart`). It works for Flutter and Dart packages, and `qedseal init` picks
it when it finds `pubspec.yaml`.

## Install

The Dart SDK, or Flutter for Flutter apps, with `package:test` as a dev dependency. Then, once, in your own terminal:

```sh
qedseal init --agents-md
```

## What each tier runs

- **T0** `dart analyze` (`flutter analyze` in a Flutter app).
- **T1** `dart test` (`flutter test`), or `adapterConfig.testCommand`.
- **T2 properties** QEDseal's property runner. Property functions in `test/qed/<path>/x.qed.dart` return `bool?`, and QEDseal runs them through a generated test file.
- **T2 mutation** QEDseal's mutation engine on the function's own lines, see
  [README.md#mutation-testing](README.md#mutation-testing).

`adapterConfig` in `qedseal.config.json` can set `testCommand`, `lintCommand`
and `mutationMaxMutants`.

## A spec

The spec for `lib/pricing.dart` is `test/qed/lib/pricing.qed.dart`. This one is from
[fixtures/example-dart](../../fixtures/example-dart).

```dart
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
```

`qedseal spec draft --function <name>` writes a placeholder there that fails on
purpose. Replace it with real properties, then a human approves it with
`qedseal spec approve test/qed/lib/pricing.qed.dart`.

## Limits

- Dafny cannot translate to Dart, so there is no T5.
