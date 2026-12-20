"""Entry points in the shape FastAPI and Django use, without either framework.

`quote` is what a FastAPI route handler body looks like (typed values in, a
dict out); `quote_view` is a Django-style view over a request's GET mapping.
QEDseal checks the pure functions they call.
"""

from collections.abc import Mapping

from shop.pricing import apply_discount


def quote(price_cents: int, percent: int) -> dict[str, int]:
    return {"price": price_cents, "total": apply_discount(price_cents, percent)}


def quote_view(get: Mapping[str, str]) -> dict[str, int]:
    return quote(int(get.get("price", "0")), int(get.get("percent", "0")))
