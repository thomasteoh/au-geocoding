#!/usr/bin/env bash
# Bring the served dataset's POIs up to date with OpenStreetMap, without
# touching the file being served: copy it (instant and nearly free on a
# reflink filesystem), apply the daily diffs to the copy, verify the copy, then
# activate it and point current.db at it for the next restart. A failure at any
# step leaves the served dataset as it was.
#
#   scripts/refresh-pois.sh DATA_DIR BIN_DIR
#
# DATA_DIR holds current.db, a symlink to the served file, which the server is
# started with. BIN_DIR holds loadoscdiff, oscchain, verify and activate.
# AUGEO_CTRL_TOKEN must be set; CTRL_URL defaults to the local service. The new
# file and the one it replaces are kept; delete older ones by hand.
set -euo pipefail
data="$(cd "${1:?usage: refresh-pois.sh DATA_DIR BIN_DIR}" && pwd)"
bin="$(cd "${2:?usage: refresh-pois.sh DATA_DIR BIN_DIR}" && pwd)"
: "${AUGEO_CTRL_TOKEN:?AUGEO_CTRL_TOKEN is not set}"
ctrl="${CTRL_URL:-http://127.0.0.1:54092/ctrl/activate}"

exec 9>"$data/.refresh.lock"
flock -n 9 || { echo "another refresh is running"; exit 1; }

served="$(readlink -f "$data/current.db")"
new="$data/national-$(date +%Y-%m-%d).db"
[ ! -e "$new" ] || { echo "$new already exists"; exit 1; }
seq_of() { sqlite3 -readonly "file:$1?mode=ro" 'SELECT replication_seq FROM poi_meta WHERE id = 1'; }

export TMPDIR="$data/.tmp" SQLITE_TMPDIR="$data/.tmp"
mkdir -p "$TMPDIR"
trap '[ "${done:-}" ] || rm -f "$new" "$new-journal" "$new.verify.json"' EXIT
cp --reflink=auto "$served" "$new"
"$bin/oscchain" -db "$new" -load "$bin/loadoscdiff"
if [ "$(seq_of "$served")" = "$(seq_of "$new")" ]; then
  echo "already up to date"; exit 0
fi
"$bin/verify" -db "$new"
"$bin/activate" -db "$new" -ctrl "$ctrl"
done=1
ln -sfn "$(basename "$new")" "$data/current.db.tmp"
mv -T "$data/current.db.tmp" "$data/current.db"
echo "serving $(basename "$new"); previous: $(basename "$served")"
