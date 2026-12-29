#!/usr/bin/env bash
# Test, build and deploy geoau to the teoh workspace, served at geoau.teoh.co.
# Run as claude; uses sudo. Copies the data files only when they have changed.
# Landmarks refresh themselves on the server each week, so they are copied only the first time, or with --places.
# A program that changes the layout of places.bin needs --places. To go back, restore both geoau.prev and places.bin.prev.
# Keys: sudo -u teoh /home/teoh/geoau/geoau --db /home/teoh/geoau/geoau.db key add "Name"
set -euo pipefail

USER_NAME="teoh"
NAME="geoau"
PORT="53070"
DOMAIN="geoau.teoh.co"
HERE="$(cd "$(dirname "$0")" && pwd)"
DEST="/home/$USER_NAME/$NAME"
UNIT_DIR="/home/$USER_NAME/.config/systemd/user"
XDG="XDG_RUNTIME_DIR=/run/user/$(id -u "$USER_NAME")"
CARGO="${CARGO:-$HOME/.cargo/bin/cargo}"
as_user() { (cd /tmp && sudo -u "$USER_NAME" env "$XDG" "$@"); }

echo "==> Testing and building"
(cd "$HERE" && "$CARGO" test --release --locked -q && "$CARGO" build --release --locked -q)

echo "==> Installing to $DEST"
as_user mkdir -p "$DEST" "$UNIT_DIR"
# Piped, because SELinux stops root services reading files moved out of another home directory.
put() { as_user tee "$2.new" >/dev/null <"$1"; as_user chmod "$3" "$2.new"; as_user mv "$2.new" "$2"; }
if as_user test -f "$DEST/geoau"; then as_user cp -p "$DEST/geoau" "$DEST/geoau.prev"; fi
put "$HERE/target/release/geoau" "$DEST/geoau" 755
for f in geoau.bin places.bin enrich.tsv history.db; do
  if [[ "$f" == places.bin && "${1:-}" != --places ]] && as_user test -f "$DEST/$f"; then continue; fi
  if ! as_user cmp -s - "$DEST/$f" <"$HERE/data/$f"; then
    if as_user test -f "$DEST/$f"; then as_user cp -p --reflink=auto "$DEST/$f" "$DEST/$f.prev"; fi
    put "$HERE/data/$f" "$DEST/$f" 644
  fi
done

as_user tee "$UNIT_DIR/$NAME.service" >/dev/null <<UNIT
[Unit]
Description=Australian address search ($DOMAIN)
After=network-online.target

[Service]
Environment=GEOAU_DATA=$DEST/geoau.bin
Environment=GEOAU_PLACES=$DEST/places.bin
Environment=GEOAU_HISTORY=$DEST/history.db
Environment=GEOAU_DB=$DEST/geoau.db
Environment=GEOAU_LISTEN=127.0.0.1:$PORT
Environment=GEOAU_REQUIRE_KEY=true
ExecStart=$DEST/geoau serve
Restart=on-failure
RestartSec=3s
NoNewPrivileges=yes
UMask=0077

[Install]
WantedBy=default.target
UNIT
as_user mkdir -p "$DEST/scripts"
put "$HERE/scripts/refresh-places.sh" "$DEST/scripts/refresh-places.sh" 755
as_user tee "$UNIT_DIR/$NAME-places.service" >/dev/null <<UNIT
[Unit]
Description=Refresh geoau landmarks from OpenStreetMap
After=network-online.target

[Service]
Type=oneshot
Environment=GEOAU_DIR=$DEST
Environment=GEOAU=$DEST/geoau
Environment=GEOAU_URL=http://127.0.0.1:$PORT
ExecStart=$DEST/scripts/refresh-places.sh
Nice=15
IOSchedulingClass=idle
MemoryMax=4G
TimeoutStartSec=2h
NoNewPrivileges=yes
UNIT
as_user tee "$UNIT_DIR/$NAME-places.timer" >/dev/null <<UNIT
[Unit]
Description=Weekly geoau landmark refresh

[Timer]
OnCalendar=Mon *-*-* 03:40:00
Persistent=true

[Install]
WantedBy=timers.target
UNIT
sudo loginctl enable-linger "$USER_NAME"
as_user systemctl --user daemon-reload
as_user systemctl --user enable "$NAME" >/dev/null 2>&1
as_user systemctl --user restart "$NAME"
as_user systemctl --user enable --now "$NAME-places.timer" >/dev/null 2>&1
curl -fsS --retry 30 --retry-delay 1 --retry-all-errors "http://127.0.0.1:$PORT/healthz" 2>/dev/null
echo
echo "==> Healthy on :$PORT"

if ! sudo grep -rqs "$DOMAIN" /etc/caddy/; then
  echo "==> Registering $DOMAIN"
  (cd /tmp && sudo -u "$USER_NAME" -i caddy-request add "$DOMAIN" "$PORT")
fi
echo "==> Done. Logs: sudo -u $USER_NAME env $XDG journalctl --user -u $NAME -f"
