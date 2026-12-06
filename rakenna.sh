#!/bin/sh
# Build and check. Rust toolchain and build output live on /Volumes/HOMEROS when that disk is there.
#   sh rakenna.sh              release build
#   sh rakenna.sh test         unit tests
#   sh rakenna.sh ci           build, tests, clippy, the example suite run passing and failing
set -e
cd "$(dirname "$0")/engine"
H=/Volumes/HOMEROS/rust
if [ -d "$H/cargo/bin" ]; then
  export RUSTUP_HOME=$H/rustup CARGO_HOME=$H/cargo CARGO_TARGET_DIR=$H/target/testcraft
  export PATH=$H/cargo/bin:$PATH
fi
case "${1:-build}" in
  test) cargo test --release ;;
  ci)
    cargo build --release
    cargo test --release
    cargo clippy --release -- -D warnings
    T="${CARGO_TARGET_DIR:-$PWD/target}/release/testcraft"
    "$T" check ../examples/*.tc
    O=$(mktemp -d)
    "$T" run ../examples/sensor-node.tc --stage production --option temp --set firmware=node-1.4.0 --no-history --quiet --out "$O/pass"
    # A unit with a low supply must fail with the reason, and exit with the number of failed tests.
    if FAKE_JIG_VDD=2.91 "$T" run ../examples/sensor-node.tc --set firmware=node-1.4.0 --no-history --quiet --out "$O/fail"; then
      echo "a failing unit passed"; exit 1
    fi
    grep -q "2.91 V below 3.2 V" "$O/fail/junit.xml"
    # A Python class through the bridge, keywords by their Python names, fields by their paths.
    (cd ../examples && PATH="$(dirname "$T"):$PATH" "$T" run python-bench.tc --no-history --quiet --out "$O/py")
    rm -rf "$O"
    ;;
  *) cargo build --release ;;
esac
