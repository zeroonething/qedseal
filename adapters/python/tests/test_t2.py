from __future__ import annotations

from qedseal_python.models import FunctionRef, RunSettings, SpecRef, T2Params
from qedseal_python.mutation import mangled_name, mutmut_module
from qedseal_python.t2 import run_t2

from .conftest import listing, write

SETTINGS = RunSettings(seed=42, numRuns=100, mutationThreshold=80, stepTimeoutMs=180_000)


def t2(root, name, start, end, properties, settings=SETTINGS, spec_file="src/shop/pricing.qed.py"):
    return run_t2(
        T2Params(
            root=str(root),
            adapterConfig={},
            settings=settings,
            function=FunctionRef("src/shop/pricing.py", name, start, end, "hash"),
            spec=SpecRef(spec_file, "hash", "S2", list(properties)),
        )
    )


def without_durations(steps):
    return [{k: v for k, v in s.items() if k != "durationMs"} for s in steps]


def test_mutmut_names():
    assert mutmut_module("src/shop/pricing.py") == "shop.pricing"
    assert mutmut_module("shop/__init__.py") == "shop"
    assert mangled_name("discount") == "x_discount"
    assert mangled_name("Cart.total") == "xǁCartǁtotal"


def test_good_spec_is_accepted_with_a_high_mutation_score(project):
    before = listing(project)
    props, mutation = t2(project, "discount", 1, 2, ["matches_the_formula", "never_above_price"])
    assert (props["tier"], props["step"], props["verdict"]) == ("T2", "properties", "accepted"), props["summary"]
    assert props["details"] == {"seed": 42, "numRuns": 100, "propertiesRun": 2, "propertiesFailed": 0}
    assert props["command"]["argv"][1:4] == ["-P", "-m", "qedseal_python.props_runner"]
    assert (mutation["step"], mutation["verdict"]) == ("mutation", "accepted"), mutation["summary"]
    d = mutation["details"]
    assert d["mutationScore"] == 100
    assert d["killed"] + d["timedOut"] == d["total"] > 0
    assert d["mutantPattern"] == "shop.pricing.x_discount__mutmut_*"
    assert mutation["command"]["argv"][1:4] == ["-P", "-m", "qedseal_python.mutation"]
    # Nothing left in the repository: no mutants/, caches or bytecode.
    assert listing(project) == before


def test_weak_spec_is_refused_by_mutation_with_survivors(project):
    props, mutation = t2(project, "discount", 1, 2, ["zero_percent_is_identity"])
    assert props["verdict"] == "accepted", props["summary"]
    assert mutation["verdict"] == "refused"
    d = mutation["details"]
    assert d["mutationScore"] < 80
    assert d["survived"] > 0
    assert d["threshold"] == 80
    assert "is below the threshold of 80%" in mutation["summary"]
    assert "x_discount__mutmut_" in mutation["summary"]


def test_method_is_found_by_its_bare_name(project):
    props, mutation = t2(project, "Cart.total", 9, 13, ["total_is_sum"])
    assert props["verdict"] == "accepted", props["summary"]
    assert mutation["details"]["mutantPattern"] == "shop.pricing.xǁCartǁtotal__mutmut_*"
    assert mutation["verdict"] == "accepted", mutation["summary"]


def test_function_without_mutants_is_skipped(project):
    _, mutation = t2(project, "noop", 16, 17, ["runs_without_error"])
    assert mutation["verdict"] == "skipped", mutation["summary"]
    assert "no mutants generated in src/shop/pricing.py:16-17" in mutation["summary"]


def test_failing_property_is_refused_with_its_shrunk_counterexample(project):
    write(
        project,
        {
            "src/shop/clamp.py": "def clamp(x: int, lo: int, hi: int) -> int:\n    return max(lo, x)\n",
            "src/shop/clamp.qed.py": (
                "from hypothesis import strategies as st\n"
                "from qedseal_python import define_spec\n"
                "from shop.clamp import clamp\n\n"
                "spec = define_spec(num_runs=300)\n\n\n"
                '@spec.property("clamp", lo=st.integers(), x=st.integers(), hi=st.integers())\n'
                "def stays_in_range(lo: int, x: int, hi: int) -> None:\n"
                "    lo, hi = sorted([lo, hi])\n"
                "    assert lo <= clamp(x, lo, hi) <= hi\n"
            ),
        },
    )

    def run(seed):
        return run_t2(
            T2Params(
                root=str(project),
                adapterConfig={},
                settings=RunSettings(seed=seed, numRuns=100, stepTimeoutMs=120_000),
                function=FunctionRef("src/shop/clamp.py", "clamp", 1, 2),
                spec=SpecRef("src/shop/clamp.qed.py", "h", "S2", ["stays_in_range"]),
            )
        )

    first = run(7)
    props, mutation = first
    assert props["verdict"] == "refused"
    assert props["details"]["numRuns"] == 300  # define_spec(num_runs=...) wins over settings.numRuns.
    assert props["details"]["counterexample"] == "stays_in_range(lo=0, x=1, hi=0)"
    assert "with counterexample stays_in_range(lo=0, x=1, hi=0)" in props["summary"]
    assert "(seed 7)" in props["summary"]
    assert mutation["verdict"] == "skipped"
    # Determinism: the same inputs give the same result.
    assert without_durations(run(7)) == without_durations(first)


def test_spec_problems(project):
    (props, _) = t2(project, "discount", 1, 2, ["no_such_property"])
    assert props["verdict"] == "refused"
    assert 'missing approved property for discount: "no_such_property"' in props["summary"]

    write(project, {"src/shop/broken.qed.py": "import does_not_exist\n"})
    steps = t2(project, "discount", 1, 2, ["matches_the_formula"], spec_file="src/shop/broken.qed.py")
    assert len(steps) == 1
    assert steps[0]["verdict"] == "could-not-tell"
    assert "could not be loaded" in steps[0]["summary"]

    steps = t2(project, "discount", 1, 2, ["x"], spec_file="src/shop/missing.qed.py")
    assert [s["verdict"] for s in steps] == ["could-not-tell"]


def test_properties_timeout_is_could_not_tell(project):
    write(
        project,
        {
            "src/shop/slow.qed.py": (
                "import time\n"
                "from qedseal_python import define_spec\n\n"
                "spec = define_spec()\n\n\n"
                '@spec.property("discount")\n'
                "def slow() -> None:\n"
                "    time.sleep(30)\n"
            )
        },
    )
    settings = RunSettings(seed=1, numRuns=5, stepTimeoutMs=1500)
    props, mutation = t2(project, "discount", 1, 2, ["slow"], settings=settings, spec_file="src/shop/slow.qed.py")
    assert props["verdict"] == "could-not-tell"
    assert props["details"]["timedOut"] is True
    assert mutation["verdict"] == "skipped"
