#!/usr/bin/env bash
# Linux -> Windows x64, using Rust's MSVC target and xwin's SDK layout.
set -euo pipefail
cd "$(dirname "$0")/.."
sdk=$(realpath "${XWIN_SDK:-$HOME/.cache/pear-windows/sdk}")
target=x86_64-pc-windows-msvc
for lib in crt/lib/x86_64 sdk/lib/um/x86_64 sdk/lib/ucrt/x86_64; do
    test -d "$sdk/$lib" || { echo "Missing $sdk/$lib (run xwin splat first)" >&2; exit 1; }
done
export CC_x86_64_pc_windows_msvc=clang-cl CXX_x86_64_pc_windows_msvc=clang-cl AR_x86_64_pc_windows_msvc=llvm-lib
export CFLAGS_x86_64_pc_windows_msvc="--target=$target -imsvc$sdk/crt/include -imsvc$sdk/sdk/include/ucrt -imsvc$sdk/sdk/include/shared -imsvc$sdk/sdk/include/um -imsvc$sdk/sdk/include/winrt"
export CXXFLAGS_x86_64_pc_windows_msvc="$CFLAGS_x86_64_pc_windows_msvc"
export CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER=rust-lld
export PEAR_RUST_SYSROOT=$(rustc --print sysroot)
export CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS="-Lnative=$sdk/crt/lib/x86_64 -Lnative=$sdk/sdk/lib/um/x86_64 -Lnative=$sdk/sdk/lib/ucrt/x86_64 --remap-path-prefix=$PWD=/src --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$HOME=/home/build --remap-path-prefix=$PEAR_RUST_SYSROOT=/rust"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target/windows}"
common=(--locked --release --target "$target" --bin pear-music)
cargo build "${common[@]}"
cargo test "${common[@]}" --no-run --message-format=json > "$CARGO_TARGET_DIR/tests.jsonl"

# Stage exactly two standalone executables. Never send Cargo metadata or the build tree.
python3 - "$CARGO_TARGET_DIR" "$target" <<'PY'
import json, os, pathlib, shutil, sys, zipfile
root = pathlib.Path(sys.argv[1])
app = root / sys.argv[2] / "release" / "pear-music.exe"
records = [json.loads(line) for line in (root / "tests.jsonl").read_text().splitlines()]
test, = [pathlib.Path(r["executable"]) for r in records
         if r.get("executable") and r["target"]["name"] == "pear-music" and r["profile"]["test"]]
paths = [pathlib.Path(os.environ["PEAR_RUST_SYSROOT"]), pathlib.Path.home(), pathlib.Path.cwd(), root, pathlib.Path(os.environ.get("CARGO_HOME", "~/.cargo")).expanduser()]
private = {str(q) for p in paths for q in (p, p.resolve())}
dest = pathlib.Path("packaging/windows/prebuilt.zip")
tmp = root / "prebuilt.zip"
with zipfile.ZipFile(tmp, "w", compression=zipfile.ZIP_DEFLATED) as z:
    for binary, name in [(app, "pear-music.exe"), (test, "pear-tests.exe")]:
        data = binary.read_bytes()
        if not data.startswith(b"MZ") or any(p.encode(enc) in data for p in private for enc in ["utf-8", "utf-16le"]):
            sys.exit(f"Invalid PE or local build path detected in {name}")
        z.writestr(name, data)
shutil.copyfile(tmp, dest)
print(f"Prepared {dest} for the Windows test branch")
PY
