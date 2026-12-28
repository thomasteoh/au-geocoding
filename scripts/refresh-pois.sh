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
# file and the two before it are kept, for rollback; older national-DATE.db files
# are deleted once the new one is being served.
set -euo pipefail
data="$(cd "${1:?usage: refresh-pois.sh DATA_DIR BIN_DIR}" && pwd)"
bin="$(cd "${2:?usage: refresh-pois.sh DATA_DIR BIN_DIR}" && pwd)"
: "${AUGEO_CTRL_TOKEN:?AUGEO_CTRL_TOKEN is not set}"
ctrl="${CTRL_URL:-http://127.0.0.1:54092/ctrl/activate}"

exec 9>"$data/.refresh.lock"
flock -n 9 || { echo "another refresh is running"; exit 1; }

served="$(readlink -f "$data/current.db")"
new="$data/national-$(date +%Y-%m-%d).db"
[ ! -e "$new" ] || new="$data/national-$(date +%Y-%m-%d-%H%M%S).db" # a second run today
[ ! -e "$new" ] || { echo "$new already exists"; exit 1; }
seq_of() { sqlite3 -readonly "file:$1?mode=ro" 'SELECT replication_seq FROM poi_meta WHERE id = 1'; }

export TMPDIR="$data/.tmp" SQLITE_TMPDIR="$data/.tmp"
mkdir -p "$TMPDIR"
# Work under a name no one would serve, so a run killed part way (a reboot)
# leaves nothing that looks like a finished dataset. The next run starts it over,
# without the journal: replaying that into a fresh copy would corrupt it.
work="$data/refresh-staging.db"
drop_work() { rm -f "$work" "$work-journal" "$work.verify.json"; }
trap drop_work EXIT
drop_work
cp --reflink=auto "$served" "$work"
"$bin/oscchain" -db "$work" -load "$bin/loadoscdiff"
if [ "$(seq_of "$served")" = "$(seq_of "$work")" ]; then
  echo "already up to date"; exit 0
fi
"$bin/verify" -db "$work"
mv "$work.verify.json" "$new.verify.json"
mv "$work" "$new"
"$bin/activate" -db "$new" -ctrl "$ctrl"
ln -sfn "$(basename "$new")" "$data/current.db.tmp"
mv -T "$data/current.db.tmp" "$data/current.db"
# Keep the file just replaced and the newest other one. Only files this script
# names are considered, so any other dataset kept here is left alone.
spare=1
for old in $(ls -1t "$data" | grep -E '^national-[0-9]{4}-[0-9]{2}-[0-9]{2}(-[0-9]{6})?\.db$'); do
  old="$data/$old"
  if [ "$old" = "$new" ] || [ "$old" = "$served" ]; then continue; fi
  if [ "$spare" -gt 0 ]; then spare=$((spare - 1)); continue; fi
  rm -f "$old" "$old.verify.json"
  echo "deleted $(basename "$old")"
done
echo "serving $(basename "$new"); previous: $(basename "$served")"
