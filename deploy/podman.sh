#!/usr/bin/env bash
# Runs a published image as a systemd user service with rootless Podman: deploy/podman.sh [TAG, default latest]
#
#   GEOAU_USER    account that runs it (default: the current user; another account needs sudo)
#   GEOAU_PORT    port on 127.0.0.1 (default 8080). An HTTPS proxy on the same machine goes in front.
#   GEOAU_FOLDER  data folder (default ~/geoau/data of that account). Holds nothing private, so it can be shared.
#   GEOAU_PRIVATE folder of keys, logs and backups (default ~/geoau/private)
#                 Settings such as sign-in go in geoau.env there, as NAME=value: see site/docs/admin.md
#   GEOAU_IMAGE   whole image name, in place of ghcr.io/thomasteoh/geoau:TAG
#
# To go back a version, run it with the older tag. The account needs `loginctl enable-linger` to start at boot.
# Loading data, keys and backups: site/docs/running.md.
set -euo pipefail

who=${GEOAU_USER:-$(id -un)}
port=${GEOAU_PORT:-8080}
image=${GEOAU_IMAGE:-ghcr.io/thomasteoh/geoau:${1:-latest}}
home=$(getent passwd "$who" | cut -d: -f6)
folder=${GEOAU_FOLDER:-$home/geoau/data}
private=${GEOAU_PRIVATE:-$home/geoau/private}
units=$home/.config/systemd/user
run=XDG_RUNTIME_DIR=/run/user/$(id -u "$who")
as_user() {
  if [[ $who == "$(id -un)" ]]; then env "$run" "$@"; else (cd / && sudo -u "$who" env "$run" "$@"); fi
}

[[ $image == localhost/* ]] || as_user podman pull -q "$image"
as_user mkdir -p "$folder" "$private/backups" "$units"
as_user chmod 700 "$private" "$private/backups"
as_user touch "$private/geoau.env"
as_user chmod 600 "$private/geoau.env"
as_user tee "$units/geoau.service" >/dev/null <<UNIT
[Unit]
Description=geoau, Australian address search
After=network-online.target

[Service]
Type=notify
NotifyAccess=all
Environment=PODMAN_SYSTEMD_UNIT=%n
ExecStart=/usr/bin/podman run --name geoau --replace --rm -d --cgroups=split --sdnotify=conmon --network host \\
  --userns keep-id:uid=65532,gid=65532 --read-only --cap-drop all --security-opt no-new-privileges \\
  -v $folder:/data:z -v $private:/private:Z -e GEOAU_DB=/private/geoau.db -e GEOAU_BACKUP_DIR=/private/backups \\
  --env-file $private/geoau.env -e GEOAU_LISTEN=127.0.0.1:$port -e GEOAU_REFRESH_DAYS=7 \\
  $image
ExecStop=/usr/bin/podman stop -t 30 -i geoau
ExecStopPost=-/usr/bin/podman rm -f -i geoau
Delegate=yes
KillMode=mixed
Restart=always
RestartSec=3s

[Install]
WantedBy=default.target
UNIT
as_user systemctl --user daemon-reload
as_user systemctl --user enable geoau 2>/dev/null
as_user systemctl --user restart geoau
# Without data the server answers 503, which still means that it runs.
for _ in $(seq 30); do
  if body=$(curl -s "http://127.0.0.1:$port/healthz"); then echo "$body"; exit 0; fi
  sleep 1
done
echo "geoau did not start. Its log: journalctl --user -u geoau, as $who" >&2
exit 1
