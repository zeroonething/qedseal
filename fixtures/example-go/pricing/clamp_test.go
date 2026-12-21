package pricing

import "testing"

func TestClampKeepsValuesInRange(t *testing.T) {
	cases := []struct{ x, lo, hi, want int }{
		{5, 0, 10, 5},
		{-3, 0, 10, 0},
		{42, 0, 10, 10},
		{0, 0, 0, 0},
	}
	for _, c := range cases {
		if got := Clamp(c.x, c.lo, c.hi); got != c.want {
			t.Errorf("Clamp(%d, %d, %d) = %d, want %d", c.x, c.lo, c.hi, got, c.want)
		}
	}
}

func TestDiscount(t *testing.T) {
	if got := Discount(1000, 25); got != 750 {
		t.Errorf("Discount(1000, 25) = %d, want 750", got)
	}
	if got := Discount(1000, 150); got != 0 {
		t.Errorf("Discount(1000, 150) = %d, want 0", got)
	}
}
