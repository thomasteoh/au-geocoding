#!/usr/bin/env bash
# Run a published geoau image as the teoh user, behind geoau.teoh.co: ./deploy.sh [tag, default latest]
# The data is in /home/teoh/geoau and is never touched here: see site/docs/running.md for loading and backups.
# To go back a version, run it with the older tag. While the package is private, teoh needs `podman login ghcr.io` once.
# Keys: sudo -iu teoh podman exec geoau geoau key add "Name"
set -euo pipefail

USER_NAME="teoh"; NAME="geoau"; PORT="53070"
IMAGE="${GEOAU_IMAGE:-ghcr.io/thomasteoh/au-geocoding/geoau:${1:-latest}}"
DEST="/home/$USER_NAME/$NAME"
UNITS="/home/$USER_NAME/.config/systemd/user"
XDG="XDG_RUNTIME_DIR=/run/user/$(id -u "$USER_NAME")"
as_user() { (cd /tmp && sudo -u "$USER_NAME" env "$XDG" "$@"); }

as_user podman image exists "$IMAGE" && [[ "$IMAGE" == localhost/* ]] || as_user podman pull -q "$IMAGE"
as_user mkdir -p "$DEST/backups" "/home/$USER_NAME/.config/containers/systemd"
as_user tee "/home/$USER_NAME/.config/containers/systemd/$NAME.container" >/dev/null <<UNIT
[Unit]
Description=Australian address search (geoau.teoh.co)
After=network-online.target

[Container]
ContainerName=$NAME
Image=$IMAGE
# The proxy is on this machine, so the server listens on this machine's own loopback address.
Network=host
UserNS=keep-id:uid=65532,gid=65532
Volume=$DEST:/data:Z
ReadOnly=true
DropCapability=ALL
NoNewPrivileges=true
Environment=GEOAU_LISTEN=127.0.0.1:$PORT
Environment=GEOAU_REFRESH_DAYS=7
Environment=GEOAU_BACKUP_DIR=/data/backups

[Service]
Restart=always
RestartSec=3s

[Install]
WantedBy=default.target
UNIT
# The units from before there was an image would take the place of this one.
if as_user test -f "$UNITS/$NAME.service"; then
  as_user systemctl --user disable --now "$NAME.service" "$NAME-places.timer" 2>/dev/null || true
  for u in "$NAME.service" "$NAME-places.service" "$NAME-places.timer"; do
    if as_user test -f "$UNITS/$u"; then as_user mv "$UNITS/$u" "$UNITS/$u.before-image"; fi
  done
fi
as_user systemctl --user daemon-reload
as_user systemctl --user restart "$NAME"
curl -fsS --retry 30 --retry-delay 1 --retry-all-errors "http://127.0.0.1:$PORT/healthz" 2>/dev/null
echo; echo "Healthy on :$PORT. Logs: sudo -u $USER_NAME env $XDG journalctl --user -u $NAME -f"
