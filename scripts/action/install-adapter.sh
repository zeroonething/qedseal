#!/usr/bin/env bash
# Install the language adapter qedseal.config.json names, when the job has not
# already installed it. TypeScript projects install @qedseal/typescript with
# their own dependencies, so only the Python adapter is handled here: it goes
# into the interpreter the config's adapter command runs (the job's Python, or
# the uv/poetry environment), at the action's version from PyPI, or from the
# action's own source when that version is not on PyPI.
set -euo pipefail

action_dir=${GITHUB_ACTION_PATH:?}
config=qedseal.config.json
if [[ ! -f "$config" ]]; then
  echo "no $config here; qedseal run will say what to do"
  exit 0
fi
id=$(jq -r '.adapter.id // empty' "$config")
if [[ "$id" != python ]]; then
  exit 0
fi

version=${INPUT_VERSION:-}
if [[ -z "$version" ]]; then
  version=$(jq -r .version "$action_dir/npm/qedseal/package.json")
fi
# PyPI spells prereleases the PEP 440 way: 0.3.0-rc.1 -> 0.3.0rc1.
pyversion=$(sed -E 's/-alpha\.?/a/; s/-beta\.?/b/; s/-rc\.?/rc/' <<<"$version")

# The adapter command ends in `-P -m qedseal_python`; what comes before it
# starts the project's interpreter.
prefix=()
while IFS= read -r part; do prefix+=("$part"); done < <(jq -r '.adapter.command[:-3][]' "$config")
if [[ ${#prefix[@]} -eq 0 ]]; then
  echo "::error title=QEDseal::adapter.command in $config is not '<python> -P -m qedseal_python'"
  exit 1
fi
python=$("${prefix[@]}" -c 'import sys; print(sys.executable)')
installed=$("$python" -c 'import qedseal_python; print(qedseal_python.__version__)' 2>/dev/null || true)
if [[ "$installed" == "$pyversion" ]]; then
  echo "qedseal-python $installed is already installed in $python"
  exit 0
fi
if [[ -n "$installed" ]]; then
  echo "::notice title=QEDseal::the project has qedseal-python $installed; the action uses $pyversion"
fi

code=$(curl -s -o /dev/null -w '%{http_code}' "https://pypi.org/pypi/qedseal-python/$pyversion/json")
if [[ "$code" == 200 ]]; then
  echo "Installing qedseal-python $pyversion from PyPI into $python"
  spec="qedseal-python[all]==$pyversion"
else
  echo "qedseal-python $pyversion is not on PyPI; installing it from the action's source"
  spec="$action_dir/adapters/python[all]"
fi
if command -v uv >/dev/null 2>&1; then
  uv pip install --python "$python" "$spec"
else
  "$python" -m pip install --disable-pip-version-check "$spec"
fi
"$python" -c 'import qedseal_python; print("qedseal-python", qedseal_python.__version__)'
