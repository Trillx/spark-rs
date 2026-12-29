#!/bin/sh
# Installs spark-server, or updates it, and starts its setup:
#   curl -fsSL https://github.com/Trillx/spark-rs/releases/latest/download/install-server.sh | sh
set -eu

fail() {
  echo "$1" >&2
  exit 1
}

# In a function, so a download that's cut off runs nothing.
main() {
  [ "$(uname -s)" = Linux ] || fail "spark-server runs on Linux."
  case "$(uname -m)" in
    x86_64 | amd64) arch=x64 ;;
    aarch64 | arm64) arch=arm64 ;;
    *) fail "There's no spark-server for this kind of computer ($(uname -m))." ;;
  esac
  command -v curl >/dev/null || fail "Install curl first."

  from="${SPARK_SERVER_FROM:-https://github.com/Trillx/spark-rs/releases/latest/download}"
  file="spark-server-linux-$arch"
  bin="$HOME/.local/bin"
  mkdir -p "$bin"
  # Beside its place, so it moves in at once, also while the old one runs.
  new="$(mktemp -d "$bin/.spark-server.XXXXXX")"
  trap 'rm -rf "$new"' EXIT

  echo "Downloading spark-server…"
  curl -fsSL -o "$new/$file" "$from/$file"
  curl -fsSL -o "$new/sums" "$from/SHA256SUMS.txt"
  (cd "$new" && grep " $file\$" sums | sha256sum -c - >/dev/null 2>&1) ||
    fail "The download isn't complete. Please try again."
  chmod 755 "$new/$file"
  mv "$new/$file" "$bin/spark-server"
  rm -rf "$new"
  trap - EXIT
  echo "Installed $("$bin/spark-server" --version) in $bin"

  # Piped into sh, the script itself is the input: the answers come from the
  # terminal.
  if [ -t 1 ] && (: </dev/tty) 2>/dev/null; then
    exec "$bin/spark-server" setup </dev/tty
  fi
  echo "Now run, in a terminal: $bin/spark-server setup"
}

main
