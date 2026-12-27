#!/bin/sh
# Tries the tmux that build.sh made as on a Mac that has neither Rex, tmux nor
# herdr: with an empty home, and those of this Mac out of sight.
set -eu
cd "$(dirname "$0")"
if [ -n "$(./tmux list-sessions 2> /dev/null)" ]; then
  echo "tmux is in use here" >&2
  exit 1
fi
cargo test -p comet-host --test here --no-run
hidden=
for name in rex tmux herdr; do
  for folder in /opt/homebrew/bin /usr/local/bin; do hidden="$hidden (literal \"$folder/$name\")"; done
done
home=$(mktemp -d)
trap 'rm -rf "$home"' EXIT
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
HOME=$home sandbox-exec -p "(version 1)(allow default)(deny file-read* process-exec $hidden)" \
  cargo test -p comet-host --test here -- --ignored
