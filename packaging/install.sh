#!/bin/sh
# Installs RAVNUX Mail. Author: RAVNUX
#   sudo ./install.sh            install
#   sudo ./install.sh --remove   uninstall (your messages stay untouched)
set -eu
PREFIX=${PREFIX:-/usr/local}
DESTDIR=${DESTDIR:-}
HERE=$(cd "$(dirname "$0")" && pwd)
B=$DESTDIR$PREFIX/bin; S=$DESTDIR$PREFIX/share
if [ -z "$DESTDIR" ] && [ "$(id -u)" != 0 ]; then
  echo "Please run with admin rights: sudo ./install.sh" >&2; exit 1
fi
if [ "${1:-}" = --remove ]; then
  rm -f "$B/ravnux-mail" "$S/applications/ravnux-mail.desktop" \
    "$S/icons/hicolor/256x256/apps/ravnux-mail.png" "$S/icons/hicolor/scalable/apps/ravnux-mail.svg"
  echo "RAVNUX Mail has been removed. Your messages are still in ~/.local/share/ravnux-mail"; exit 0
fi
umask 022
mkdir -p "$B" "$S/applications" "$S/icons/hicolor/256x256/apps" "$S/icons/hicolor/scalable/apps"
put() { cp "$HERE/$1" "$2.new"; chmod "$3" "$2.new"; [ "$(id -u)" != 0 ] || chown 0:0 "$2.new"; mv -f "$2.new" "$2"; }
put ravnux-mail "$B/ravnux-mail" 755
put ravnux-mail.desktop "$S/applications/ravnux-mail.desktop" 644
put icon.png "$S/icons/hicolor/256x256/apps/ravnux-mail.png" 644
put icon.svg "$S/icons/hicolor/scalable/apps/ravnux-mail.svg" 644
echo "Done. Start \"RAVNUX Mail\" from your application menu or run ravnux-mail."
