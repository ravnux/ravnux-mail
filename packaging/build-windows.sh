#!/bin/sh
# Builds the Windows packages for 64 and 32 bit into dist/. Author: RAVNUX
# Runs on Linux. Needs: Rust with the targets x86_64-pc-windows-gnu and
# i686-pc-windows-gnu, mingw-w64, cmake, nasm and zip.
# Run packaging/build.sh first, it empties dist/.
set -eu
cd "$(dirname "$0")/.."
V=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
# Keep paths of the build machine out of the finished program.
R="--remap-path-prefix=$HOME=/b --remap-path-prefix=$PWD=/b/ravnux-mail"
mkdir -p dist
for A in x86_64:x64 i686:x86; do
  T=${A%:*}-pc-windows-gnu; N=${A#*:}
  # shellcheck disable=SC2086
  CFLAGS="-ffile-prefix-map=$HOME=/b" RUSTFLAGS="$R -C target-feature=+crt-static" cargo build --release --locked -p ravnux-mail --target "$T" --target-dir target/windows ${CARGO_EXTRA:-}
  E=target/windows/$T/release/ravnux-mail.exe
  # The installer is the program itself, it goes by its name.
  cp "$E" "dist/RAVNUX-Mail-Setup-$V-$N.exe"
  D=ravnux-mail-$V-windows-$N
  rm -rf "dist/$D" "dist/$D.zip"; mkdir -p "dist/$D/licenses"
  cp "$E" "dist/$D/ravnux-mail.exe"
  sed 's/$/\r/' packaging/README-windows.txt > "dist/$D/README.txt"
  cp assets/*-LICENSE.txt crates/core/providers.txt "dist/$D/licenses/"
  (cd dist && zip -qrX "$D.zip" "$D")
  rm -rf "dist/$D"
done
(cd dist && sha256sum ./*.tar.gz ./*.deb ./*.rpm ./*.exe ./*.zip > SHA256SUMS)
# Browsers often block setup files, so they are offered in ZIP files. The
# checksums are those of the setup files inside.
for N in x64 x86; do
  (cd dist && zip -qX "RAVNUX-Mail-Setup-$V-$N.zip" "RAVNUX-Mail-Setup-$V-$N.exe")
done
