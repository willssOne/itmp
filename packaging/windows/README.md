# Build and verify Windows x64 from Linux

The Linux host builds the app and its Rust test harness with the MSVC target,
Clang and Rust's bundled LLD. GitHub runs both on Windows, checks Cinema,
builds the MSI and tests installation and removal. Pushing a tag does not
compile Windows binaries. To compare against a native build, manually dispatch
the Windows verification workflow on the source branch.

## Set up once

Install Rust, Clang (including clang-cl), LLVM (llvm-rc and llvm-lib), Python 3
and xwin. Review Microsoft's license when xwin prompts. Use a checkout and SDK
path without spaces.

```sh
rustup target add x86_64-pc-windows-msvc
mkdir -p "$HOME/.cache/pear-windows"
(cd "$HOME/.cache/pear-windows" && xwin --arch x86_64 splat --output sdk)
```

Set XWIN_SDK to use a different SDK directory. Keep the Cargo target directory
between runs for faster rebuilds. DirectX shaders are embedded as HLSL and
compiled by Windows when needed. A native Windows build uses fxc at build time.

## Verify a source commit

1. Start with a clean source branch. Run `scripts/windows-build.sh` from the
   repository root. Stop on failure. The archive contains only pear-music.exe
   and pear-tests.exe. Both are checked for local build paths.
2. Inspect `but diff`. Commit only `packaging/windows/prebuilt.zip` on a new
   disposable branch above the source commit. For example, replace the
   placeholders below with the source branch, a unique run name and the file ID.

   ```sh
   but commit --above <source-branch> -b windows-check/<run> -m "Verify Windows binaries" <zip-id>
   but push windows-check/<run>
   ```

3. Inspect the Windows verification run and the cinema-shots artifact.
   The pear-music-windows-x86_64 artifact contains the verified executable
   and installer. Keep the archive commit out of the source branch and tag
   only the source commit when releasing.
