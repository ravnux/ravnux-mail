#!/bin/sh
# Builds the release packages into dist/. Author: RAVNUX
# Needs: Rust, cargo-zigbuild, zig, cmake, dpkg-deb and rpmbuild.
set -eu
cd "$(dirname "$0")/.."
V=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
T=x86_64-unknown-linux-gnu
# Keep paths of the build machine out of the finished program.
R="--remap-path-prefix=$HOME=/b --remap-path-prefix=$PWD=/b/ravnux-mail"
CFLAGS="-ffile-prefix-map=$HOME=/b" RUSTFLAGS="$R" cargo zigbuild --release --locked -p ravnux-mail --target $T.2.17 --target-dir target/release-build

N=ravnux-mail-$V-linux-x86_64
rm -rf dist; mkdir -p "dist/$N/licenses"
cp target/release-build/$T/release/ravnux-mail "dist/$N/"
cp packaging/install.sh packaging/ravnux-mail.desktop packaging/README.txt assets/icon.png assets/icon.svg "dist/$N/"
cp assets/*-LICENSE.txt crates/core/providers.txt "dist/$N/licenses/"
chmod 755 "dist/$N/ravnux-mail" "dist/$N/install.sh"; chmod 644 "dist/$N/ravnux-mail.desktop"
tar -C dist --owner=0 --group=0 --numeric-owner -czf "dist/$N.tar.gz" "$N"

# Package for Debian, Ubuntu and Mint
D=dist/deb; mkdir -p $D/DEBIAN
DESTDIR=$D PREFIX=/usr sh "dist/$N/install.sh" >/dev/null
mkdir -p $D/usr/share/doc/ravnux-mail; cp assets/*-LICENSE.txt crates/core/providers.txt $D/usr/share/doc/ravnux-mail/
cat > $D/DEBIAN/control <<C
Package: ravnux-mail
Version: $V
Section: mail
Priority: optional
Architecture: amd64
Maintainer: RAVNUX
Depends: libc6 (>= 2.17), ca-certificates
Recommends: libgl1, libegl1, xdg-utils, gnome-keyring | kwalletmanager | keepassxc
Description: mail program that puts safety first
 Reads and sends mail, stores it encrypted, checks senders, warns about
 phishing and never loads trackers or active content.
C
dpkg-deb --root-owner-group -Zxz -b $D "dist/ravnux-mail_${V}_amd64.deb" >/dev/null
rm -rf $D

# Package for Fedora and openSUSE
P=$PWD/dist/rpm; mkdir -p "$P"
cat > "$P/ravnux-mail.spec" <<C
%global debug_package %{nil}
%global __os_install_post %{nil}
%global _build_id_links none
Name: ravnux-mail
Version: $V
Release: 1
Summary: Mail program that puts safety first
License: Proprietary AND MPL-2.0 AND OFL-1.1
Vendor: RAVNUX
Packager: RAVNUX
Group: Applications/Internet
AutoReqProv: no
Requires: glibc >= 2.17
Requires: ca-certificates
Recommends: xdg-utils
Recommends: gnome-keyring

%description
Reads and sends mail, stores it encrypted, checks senders, warns about
phishing and never loads trackers or active content.

%install
DESTDIR=%{buildroot} PREFIX=/usr sh "$PWD/dist/$N/install.sh" >/dev/null
mkdir -p %{buildroot}/usr/share/licenses/ravnux-mail
cp "$PWD/dist/$N/licenses/"* %{buildroot}/usr/share/licenses/ravnux-mail/

%files
%defattr(-,root,root,-)
/usr/bin/ravnux-mail
/usr/share/applications/ravnux-mail.desktop
/usr/share/icons/hicolor/256x256/apps/ravnux-mail.png
/usr/share/icons/hicolor/scalable/apps/ravnux-mail.svg
/usr/share/licenses/ravnux-mail
C
rpmbuild -bb --quiet --target x86_64 --define "_topdir $P" --define "_buildhost ravnux" --define "_binary_payload w19.zstdio" "$P/ravnux-mail.spec"
mv "$P"/RPMS/x86_64/*.rpm dist/; rm -rf "$P"
(cd dist && sha256sum ./*.tar.gz ./*.deb ./*.rpm > SHA256SUMS)
