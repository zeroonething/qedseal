"""define_spec: how a ``<module>.qed.py`` spec file declares properties.

A spec file sits beside the module it covers::

    # src/shop/pricing.qed.py covers src/shop/pricing.py
    from hypothesis import strategies as st
    from qedseal_python import define_spec
    from shop.pricing import clamp

    spec = define_spec(num_runs=200, t4=["clamp"])   # every kwarg is optional

    @spec.property("clamp", lo=st.integers(), x=st.integers(), hi=st.integers())
    def values_inside_are_unchanged(lo: int, x: int, hi: int) -> None:
        lo, x, hi = sorted([lo, x, hi])
        assert clamp(x, lo, hi) == x

The Rust core finds specs statically, so keep this shape: a module-level
``spec = define_spec(...)`` and ``@spec.property("<target>", ...)`` decorators on
top-level ``def``s. The first positional argument is the target function's name;
a method is keyed by its bare name (``"total"`` covers ``Cart.total``), as in the
TypeScript adapter. The property's name is the ``def``'s name; the
keyword arguments are Hypothesis strategies, one per parameter. A parameter
without a strategy is drawn with ``st.from_type`` of its annotation.

``t5`` opts functions in to T5: their Dafny model (``pricing.qed.dfy`` beside
``pricing.py``) is proven, then compared with the shipped function on argument
tuples drawn from the strategy given here, keyed like properties::

    spec = define_spec(t5={"clamp": st.tuples(st.integers(), st.integers(), st.integers())})

Each drawn value is one call's arguments: a tuple is spread, anything else is a
single argument. Keep the ``t5`` keys string literals: the core reads them
statically.
"""

from __future__ import annotations

from collections.abc import Callable, Mapping, Sequence
from types import MappingProxyType
from typing import TYPE_CHECKING, Any, NamedTuple, TypeVar

if TYPE_CHECKING:
    from hypothesis.strategies import SearchStrategy

SPEC_VERSION = "spec/v0"

F = TypeVar("F", bound=Callable[..., Any])


class SpecError(ValueError):
    """A spec file declared something that cannot be a valid spec."""


class Property(NamedTuple):
    """One approved property of a target function."""

    name: str
    function: Callable[..., Any]
    strategies: Mapping[str, SearchStrategy[Any]]


class Spec:
    """The object ``define_spec`` returns. Properties register on it in definition order."""

    __qedseal__ = SPEC_VERSION

    def __init__(
        self,
        num_runs: int | None = None,
        t4: Sequence[str] | None = None,
        t5: Mapping[str, SearchStrategy[Any]] | None = None,
    ) -> None:
        if num_runs is not None and (isinstance(num_runs, bool) or not isinstance(num_runs, int) or num_runs < 1):
            raise SpecError(f"num_runs must be a positive integer, got {num_runs!r}")
        if t4 is not None and (isinstance(t4, str) or not all(isinstance(name, str) for name in t4)):
            raise SpecError("t4 must be a list of function names")
        if t5 is not None:
            if not isinstance(t5, Mapping):
                raise SpecError("t5 must be a dict of function name -> Hypothesis strategy")
            for name, strategy in t5.items():
                if not isinstance(name, str) or name == "":
                    raise SpecError(f"t5 keys must be function names, got {name!r}")
                if not _is_strategy(strategy):
                    raise SpecError(f"t5[{name!r}] must be a Hypothesis strategy, got {type(strategy).__name__}")
        self._num_runs = num_runs
        self._t4: list[str] = list(t4) if t4 is not None else []
        self._t5: dict[str, SearchStrategy[Any]] = dict(t5) if t5 is not None else {}
        self._registry: dict[str, list[Property]] = {}

    @property
    def num_runs(self) -> int | None:
        """Examples per property; the run's ``settings.numRuns`` applies when ``None``."""
        return self._num_runs

    @property
    def t4(self) -> list[str]:
        """Names of the functions this spec asks to be checked at T4."""
        return list(self._t4)

    @property
    def t5(self) -> dict[str, SearchStrategy[Any]]:
        """Function name -> the strategy of argument tuples its T5 differential test draws."""
        return dict(self._t5)

    def t5_for(self, function_name: str) -> SearchStrategy[Any] | None:
        """The T5 strategy of one function, keyed like :meth:`properties_for`."""
        key = function_name.rsplit(".", 1)[-1]
        if key in self._t5:
            return self._t5[key]
        return self._t5.get(function_name)

    def registry(self) -> dict[str, list[Property]]:
        """Target function name -> its properties, in definition order."""
        return {target: list(props) for target, props in self._registry.items()}

    def properties_for(self, function_name: str) -> list[Property]:
        """The properties of one function, as the core names it (``clamp`` or ``Cart.total``).

        Spec keys are bare names: a method is keyed by its own name, so ``"total"``
        covers ``Cart.total``, as in the TypeScript adapter.
        """
        key = function_name.rsplit(".", 1)[-1]
        if key in self._registry:
            return list(self._registry[key])
        if function_name in self._registry:
            return list(self._registry[function_name])
        return []

    def property(self, target: str, /, **strategies: SearchStrategy[Any]) -> Callable[[F], F]:
        """Register the decorated function as a property of ``target``.

        The decorated function is returned unchanged, so it can still be called directly.
        """
        if not isinstance(target, str) or target == "":
            raise SpecError("the first argument of spec.property must be the target function's name")

        def register(fn: F) -> F:
            name = getattr(fn, "__name__", None)
            if not isinstance(name, str) or not callable(fn):
                raise SpecError(f"spec.property({target!r}) must decorate a function")
            existing = self._registry.setdefault(target, [])
            if any(p.name == name for p in existing):
                raise SpecError(f"property {name!r} of {target!r} is defined twice")
            existing.append(Property(name, fn, MappingProxyType(dict(strategies))))
            return fn

        return register


def define_spec(
    *,
    num_runs: int | None = None,
    t4: Sequence[str] | None = None,
    t5: Mapping[str, SearchStrategy[Any]] | None = None,
) -> Spec:
    """Create the spec object of a ``*.qed.py`` file. Assign it to a module-level ``spec``.

    ``num_runs``: examples per property (and per T5 differential test), in place
    of the run's ``settings.numRuns``. ``t4``: names of the functions CrossHair
    checks at T4. ``t5``: function name -> a Hypothesis strategy of argument
    tuples; each listed function is compared with its proven Dafny model at T5.
    """
    return Spec(num_runs=num_runs, t4=t4, t5=t5)


def _is_strategy(value: object) -> bool:
    from hypothesis import strategies as st

    return isinstance(value, st.SearchStrategy)


def is_spec(value: object) -> bool:
    return isinstance(value, Spec) or getattr(type(value), "__qedseal__", None) == SPEC_VERSION
