#!/bin/bash
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
source_dir=${1:?Pass the Pear Music desktop source directory}
build="$HOME/.cache/pear-connect"
mkdir -p "$build"
stage=$(mktemp -d "$build/source.XXXXXXXX")
cp -R "$source_dir"/{Cargo.toml,Cargo.lock,build.rs,src,assets,vendor,scripts} "$stage/"
cp "$here/control.rs" "$stage/src/pear_connect.rs"
cd "$stage"
grep -q 'self.pb = self.player.poll_state();' src/main.rs
grep -q '^mod pear_connect;' src/main.rs || sed -i '1i mod pear_connect;' src/main.rs
grep -q 'pear_connect::poll(self)' src/main.rs || sed -i '/self.pb = self.player.poll_state();/a\        pear_connect::poll(self);' src/main.rs
export CARGO_TARGET_DIR="$build/target"
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_DEV_INCREMENTAL=false
export RUSTFLAGS="-C link-arg=-fuse-ld=mold"
cargo build --offline --locked --jobs 4 --bin pear-music
install -Dm755 "$build/target/debug/pear-music" "$HOME/.local/lib/pear-connect/desktop"
