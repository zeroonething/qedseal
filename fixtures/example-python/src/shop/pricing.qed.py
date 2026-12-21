"""QEDseal spec for src/shop/pricing.py: Hypothesis properties per function.

`clamp` opts in to T4: CrossHair checks its properties over every path, using
the type annotations (unbounded ints), not the strategies below. It also opts
in to T5: its Dafny model (src/shop/pricing.qed.dfy) is compared with clamp on
the argument tuples `t5` generates.
"""

from hypothesis import assume
from hypothesis import strategies as st
from qedseal_python import define_spec

from shop.pricing import apply_discount, clamp

ints = st.integers(min_value=-10_000, max_value=10_000)
small = st.integers(min_value=-20, max_value=20)
# T5 draws (x, lo, hi) with a non-empty range, the model's precondition.
clamp_args = st.tuples(small, small, small).filter(lambda a: a[1] <= a[2])

spec = define_spec(num_runs=200, t4=["clamp"], t5={"clamp": clamp_args})

cents = st.integers(min_value=0, max_value=10_000_000)
percents = st.integers(min_value=-50, max_value=150)


@spec.property("clamp", x=ints, lo=ints, hi=ints)
def result_is_within_the_range(x: int, lo: int, hi: int) -> None:
    assume(lo <= hi)
    assert lo <= clamp(x, lo, hi) <= hi


@spec.property("clamp", x=ints, lo=ints, hi=ints)
def values_inside_are_unchanged(x: int, lo: int, hi: int) -> None:
    assume(lo <= x <= hi)
    assert clamp(x, lo, hi) == x


@spec.property("clamp", x=ints, lo=ints, hi=ints)
def values_outside_go_to_the_nearest_end(x: int, lo: int, hi: int) -> None:
    assume(lo <= hi)
    if x < lo:
        assert clamp(x, lo, hi) == lo
    if x > hi:
        assert clamp(x, lo, hi) == hi


@spec.property("clamp", x=ints, lo=ints, hi=ints)
def an_empty_range_is_refused(x: int, lo: int, hi: int) -> None:
    assume(lo > hi)
    try:
        clamp(x, lo, hi)
    except ValueError as e:
        assert str(e) == "empty range"
        return
    raise AssertionError("an empty range was accepted")


@spec.property("apply_discount", price=cents, percent=percents)
def never_negative_and_never_above_the_price(price: int, percent: int) -> None:
    assert 0 <= apply_discount(price, percent) <= price


@spec.property("apply_discount", price=cents, percent=percents)
def matches_the_exact_rounded_discount(price: int, percent: int) -> None:
    rate = min(max(percent, 0), 100)
    discount = (price * rate + 50) // 100
    assert apply_discount(price, percent) == price - discount


@spec.property("apply_discount", price=cents)
def zero_percent_keeps_the_price_and_full_percent_frees_it(price: int) -> None:
    assert apply_discount(price, 0) == price
    assert apply_discount(price, 100) == 0
    assert apply_discount(price, 101) == 0


@spec.property("apply_discount", price=st.integers(min_value=-10_000, max_value=-1), percent=percents)
def a_negative_price_is_refused(price: int, percent: int) -> None:
    try:
        apply_discount(price, percent)
    except ValueError as e:
        assert str(e) == "negative price"
        return
    raise AssertionError("a negative price was accepted")
