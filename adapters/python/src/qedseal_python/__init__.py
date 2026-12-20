"""QEDseal adapter for Python, and the spec API used by ``*.qed.py`` files."""

from qedseal_python.spec import SPEC_VERSION, Property, Spec, SpecError, define_spec

__version__ = "0.3.0"

__all__ = ["SPEC_VERSION", "Property", "Spec", "SpecError", "__version__", "define_spec"]
