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
as_user mkdir -p "$DEST/backups" "$UNITS"
# The units from before there was an image are kept, renamed, in case they are needed again.
if as_user test -f "$UNITS/$NAME-places.timer"; then
  as_user systemctl --user disable --now "$NAME-places.timer"
  for u in "$NAME.service" "$NAME-places.service" "$NAME-places.timer"; do
    if as_user test -f "$UNITS/$u"; then as_user cp -p "$UNITS/$u" "$UNITS/$u.before-image"; fi
  done
  as_user rm -f "$UNITS/$NAME-places.service" "$UNITS/$NAME-places.timer"
fi
as_user tee "$UNITS/$NAME.service" >/dev/null <<UNIT
[Unit]
Description=Australian address search (geoau.teoh.co)
After=network-online.target

[Service]
Type=notify
NotifyAccess=all
Environment=PODMAN_SYSTEMD_UNIT=%n
# The proxy is on this machine, so the server listens on this machine's own loopback address.
ExecStart=/usr/bin/podman run --name $NAME --replace --rm -d --cgroups=split --sdnotify=conmon --network host \\
  --userns keep-id:uid=65532,gid=65532 --read-only --cap-drop all --security-opt no-new-privileges \\
  -v $DEST:/data:Z -e GEOAU_LISTEN=127.0.0.1:$PORT -e GEOAU_REFRESH_DAYS=7 -e GEOAU_BACKUP_DIR=/data/backups \\
  $IMAGE
ExecStop=/usr/bin/podman stop -t 30 -i $NAME
ExecStopPost=-/usr/bin/podman rm -f -i $NAME
Delegate=yes
KillMode=mixed
Restart=always
RestartSec=3s

[Install]
WantedBy=default.target
UNIT
as_user systemctl --user daemon-reload
as_user systemctl --user enable "$NAME" 2>/dev/null
as_user systemctl --user restart "$NAME"
curl -fsS --retry 30 --retry-delay 1 --retry-all-errors "http://127.0.0.1:$PORT/healthz" 2>/dev/null
echo; echo "Healthy on :$PORT. Logs: sudo -u $USER_NAME env $XDG journalctl --user -u $NAME -f"
