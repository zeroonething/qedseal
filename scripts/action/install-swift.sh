#!/usr/bin/env bash
# Install the latest Swift toolchain with swiftly, swift.org's installer, for
# runners that do not have Swift (GitHub's Ubuntu and macOS images do).
set -euo pipefail

if command -v swift >/dev/null 2>&1; then
  swift --version
  exit 0
fi
dir=$(mktemp -d)
cd "$dir"
case "$(uname -s)" in
  Linux)
    curl -fsSLO "https://download.swift.org/swiftly/linux/swiftly-$(uname -m).tar.gz"
    tar zxf "swiftly-$(uname -m).tar.gz"
    ./swiftly init --assume-yes --quiet-shell-followup --skip-install
    # shellcheck disable=SC1091
    . "${SWIFTLY_HOME_DIR:-$HOME/.local/share/swiftly}/env.sh"
    ;;
  Darwin)
    curl -fsSLO https://download.swift.org/swiftly/darwin/swiftly.pkg
    installer -pkg swiftly.pkg -target CurrentUserHomeDirectory
    "$HOME/.swiftly/bin/swiftly" init --assume-yes --quiet-shell-followup --skip-install
    # shellcheck disable=SC1091
    . "${SWIFTLY_HOME_DIR:-$HOME/.swiftly}/env.sh"
    ;;
  *)
    echo "::error title=QEDseal::no Swift installer for $(uname -s); install Swift before the QEDseal action"
    exit 1
    ;;
esac
hash -r
swiftly install latest --assume-yes --post-install-file "$dir/post.sh"
if [[ -s "$dir/post.sh" ]]; then
  # Packages swiftly says the toolchain needs (apt on Ubuntu and Debian).
  if [[ "$(id -u)" == 0 ]]; then bash "$dir/post.sh"; else sudo bash "$dir/post.sh"; fi
fi
echo "${SWIFTLY_BIN_DIR:?}" >>"${GITHUB_PATH:-/dev/null}"
swift --version
