"""Prices are whole cents, so every result is exact."""


def clamp(x: int, lo: int, hi: int) -> int:
    """Restrict x to [lo, hi]. An empty range (lo > hi) is a ValueError."""
    if lo > hi:
        raise ValueError("empty range")
    if x < lo:
        return lo
    return min(x, hi)


def apply_discount(price_cents: int, percent: int) -> int:
    """The price after taking `percent` off, with percent clamped to 0..100.

    The discount is rounded half up to a whole cent.
    """
    if price_cents < 0:
        raise ValueError("negative price")
    rate = clamp(percent, 0, 100)
    # Half up: add half a cent before the floor division.
    discount = (price_cents * rate + 50) // 100
    return price_cents - discount
