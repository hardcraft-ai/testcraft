#!/bin/sh
# Build and check. Rust toolchain and build output live on /Volumes/HOMEROS when that disk is there.
#   sh rakenna.sh              release build
#   sh rakenna.sh test         unit tests
#   sh rakenna.sh ci           build, tests, clippy, the example suite run passing and failing
#   sh rakenna.sh install      build, the command to ~/.local/bin and the skills linked into ~/.claude/skills
#   sh rakenna.sh vscode       the VS Code extension as vscode/testcraft-X.Y.Z.vsix, the skills packed in it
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
    # Runs made away from the history go into it once, and the history makes a site without the machine's paths.
    export TESTCRAFT_HOME="$O/home"
    "$T" init demo >/dev/null
    "$T" add "$O/pass" "$O/fail/output.json" | grep "2 run(s) added" >/dev/null
    "$T" add "$O/pass" | grep "already in demo" >/dev/null
    "$T" web "$O/site" | grep "2 runs, 1 units, 2 new run page" >/dev/null
    test -f "$O/site/r/$(ls "$O/site/r" | head -1)/report.html"
    if grep -q "$O" "$O/site/runs.json"; then echo "the site names the machine's paths"; exit 1; fi
    grep -q '"number":2.91' "$O/site/runs.json"
    unset TESTCRAFT_HOME
    echo "history add and web: ok"
    rm -rf "$O"
    ;;
  install)
    cargo build --release
    mkdir -p "$HOME/.local/bin" "$HOME/.claude/skills"
    install -m 755 "${CARGO_TARGET_DIR:-target}/release/testcraft" "$HOME/.local/bin/testcraft"
    for s in "$PWD"/../skill/*; do
      d="$HOME/.claude/skills/$(basename "$s")"
      if [ -e "$d" ] && [ ! -L "$d" ]; then echo "left as it is: $d"; continue; fi
      ln -sfn "$s" "$d"
    done
    "$HOME/.local/bin/testcraft" version
    ;;
  vscode)
    cd ../vscode
    rm -rf media && mkdir media && cp -R ../skill media/skills
    cp ../LICENSE LICENSE
    npx --yes @vscode/vsce@3.2.1 package --no-dependencies --allow-missing-repository
    rm -rf media LICENSE
    ;;
  *) cargo build --release ;;
esac
