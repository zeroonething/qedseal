"""Prices in whole cents, so every result is exact."""


def clamp(x: int, lo: int, hi: int) -> int:
    """Restrict x to [lo, hi]. An empty range (lo > hi) is a ValueError."""
    if lo > hi:
        raise ValueError("empty range")
    return max(lo, min(x, hi))


def apply_discount(price_cents: int, percent: int) -> int:
    """The price after taking `percent` off, with percent clamped to 0..100.

    The discount is rounded half up to a whole cent, so the result is never
    negative and never above the price.
    """
    if price_cents < 0:
        raise ValueError("negative price")
    rate = clamp(percent, 0, 100)
    discount = (price_cents * rate + 50) // 100
    return price_cents - discount


class Cart:
    """A list of line items, each (unit price in cents, quantity)."""

    def __init__(self) -> None:
        self.items: list[tuple[int, int]] = []

    def add(self, price_cents: int, qty: int) -> None:
        if price_cents < 0 or qty < 0:
            raise ValueError("negative price or quantity")
        self.items.append((price_cents, qty))

    def total(self) -> int:
        return sum(price * qty for price, qty in self.items)
