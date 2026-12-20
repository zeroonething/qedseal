import pytest

from shop.api import quote, quote_view
from shop.pricing import Cart, apply_discount, clamp


def test_clamp_keeps_values_inside() -> None:
    assert clamp(5, 0, 10) == 5
    assert clamp(-3, 0, 10) == 0
    assert clamp(42, 0, 10) == 10


def test_clamp_rejects_an_empty_range() -> None:
    with pytest.raises(ValueError, match="empty range"):
        clamp(1, 10, 0)


def test_apply_discount_takes_the_percentage_off() -> None:
    assert apply_discount(1000, 10) == 900
    assert apply_discount(80, 0) == 80
    assert apply_discount(999, 50) == 499


def test_apply_discount_clamps_the_percentage() -> None:
    assert apply_discount(1000, 150) == 0
    assert apply_discount(1000, -5) == 1000


def test_cart_total() -> None:
    cart = Cart()
    cart.add(250, 2)
    cart.add(100, 3)
    assert cart.total() == 800


def test_entry_points() -> None:
    assert quote(1000, 10) == {"price": 1000, "total": 900}
    assert quote_view({"price": "1000", "percent": "10"}) == {"price": 1000, "total": 900}
