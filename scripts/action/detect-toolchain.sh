#!/usr/bin/env bash
# Say which language toolchain the project needs and what the runner lacks,
# so the action's setup steps install only what is missing. Outputs
# need-<tool>=true for each missing toolchain.
set -euo pipefail

out=${GITHUB_OUTPUT:-/dev/stdout}
config=qedseal.config.json
id=""
if [[ -f "$config" ]]; then
  id=$(jq -r '.adapter.id // empty' "$config")
fi
echo "adapter=$id" >>"$out"

need() { # need <output-name> <command>...
  local name=$1
  shift
  for c in "$@"; do
    if command -v "$c" >/dev/null 2>&1; then
      return 0
    fi
  done
  echo "need-$name=true" >>"$out"
  echo "QEDseal: installing $name for the $id adapter"
}

case "$id" in
  go) need go go ;;
  java | kotlin) need java java ;;
  scala)
    need java java
    need sbt sbt
    ;;
  csharp) need dotnet dotnet ;;
  php) need php php ;;
  ruby) need ruby ruby ;;
  elixir) need beam mix ;;
  dart)
    if grep -q 'sdk: flutter' pubspec.yaml 2>/dev/null; then
      command -v flutter >/dev/null 2>&1 || echo "::warning title=QEDseal::this is a Flutter app; set up Flutter (for example subosito/flutter-action) before the QEDseal action"
    else
      need dart dart
    fi
    ;;
  swift) need swift swift ;;
  *) ;;
esac
