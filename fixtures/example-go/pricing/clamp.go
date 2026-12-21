// Package pricing holds the pricing rules QEDseal checks in this fixture.
package pricing

// Clamp returns x limited to the range lo..hi (lo <= hi).
func Clamp(x, lo, hi int) int {
	if x < lo {
		return lo
	}
	if x > hi {
		return hi
	}
	return x
}

// Discount applies a percentage discount to a price in cents, clamped to 0..100 percent.
func Discount(cents, percent int) int {
	p := Clamp(percent, 0, 100)
	return cents - cents*p/100
}
