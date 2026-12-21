import 'package:shop/pricing.dart';
import 'package:test/test.dart';

void main() {
  test('clamps into range', () {
    expect(clamp(5, 0, 10), equals(5));
    expect(clamp(-3, 0, 10), equals(0));
    expect(clamp(42, 0, 10), equals(10));
  });

  test('discounts', () {
    expect(discount(1000, 25), equals(750));
    expect(discount(1000, 150), equals(0));
  });
}
