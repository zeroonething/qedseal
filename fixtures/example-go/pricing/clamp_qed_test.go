// QEDseal spec for pricing/clamp.go: rapid properties a human approves with
// `qedseal spec approve pricing/clamp_qed_test.go`. QEDseal runs them with a
// fixed seed and run count (-rapid.seed, -rapid.checks).
package pricing

import (
	"testing"

	"pgregory.net/rapid"
)

// qedseal: runs=200
// qedseal: property Clamp "the result is within the range"
func TestQedClampWithinRange(t *testing.T) {
	rapid.Check(t, func(t *rapid.T) {
		lo := rapid.IntRange(-10000, 10000).Draw(t, "lo")
		hi := rapid.IntRange(lo, 10000).Draw(t, "hi")
		x := rapid.IntRange(-20000, 20000).Draw(t, "x")
		got := Clamp(x, lo, hi)
		if got < lo || got > hi {
			t.Fatalf("Clamp(%d, %d, %d) = %d, outside the range", x, lo, hi, got)
		}
	})
}

// qedseal: property Clamp "values already in range are unchanged"
func TestQedClampIdentity(t *testing.T) {
	rapid.Check(t, func(t *rapid.T) {
		lo := rapid.IntRange(-10000, 10000).Draw(t, "lo")
		hi := rapid.IntRange(lo, 10000).Draw(t, "hi")
		x := rapid.IntRange(lo, hi).Draw(t, "x")
		if got := Clamp(x, lo, hi); got != x {
			t.Fatalf("Clamp(%d, %d, %d) = %d, want %d", x, lo, hi, got, x)
		}
	})
}

// qedseal: property Clamp "values outside the range go to the nearest end"
func TestQedClampEnds(t *testing.T) {
	rapid.Check(t, func(t *rapid.T) {
		lo := rapid.IntRange(-10000, 10000).Draw(t, "lo")
		hi := rapid.IntRange(lo, 10000).Draw(t, "hi")
		below := rapid.IntRange(-20000, lo).Draw(t, "below")
		above := rapid.IntRange(hi, 20000).Draw(t, "above")
		if got := Clamp(below, lo, hi); got != lo {
			t.Fatalf("Clamp(%d, %d, %d) = %d, want %d", below, lo, hi, got, lo)
		}
		if got := Clamp(above, lo, hi); got != hi {
			t.Fatalf("Clamp(%d, %d, %d) = %d, want %d", above, lo, hi, got, hi)
		}
	})
}

// qedseal: t5 Clamp args=int(-1000..1000), int(-1000..1000), int(-1000..1000) requires=a1 <= a2
