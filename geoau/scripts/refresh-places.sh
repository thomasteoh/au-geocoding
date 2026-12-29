#!/usr/bin/env bash
# Download the current OpenStreetMap extract for Australia and rebuild places.bin.
#   GEOAU_DIR   folder holding geoau.bin and places.bin (default: data)
#   GEOAU       the program (default: target/release/geoau)
#   GEOAU_URL   the running server; when set, the geoau user service is restarted and checked,
#               and the old landmarks are put back if it does not come up
# Facts from other open data, in enrich.tsv beside them, are laid over the map if that file is there.
# The current file stays in place unless the new one passes every check.
set -euo pipefail
cd "$(dirname "$(readlink -f "$0")")/.."
D="${GEOAU_DIR:-data}"; G="${GEOAU:-target/release/geoau}"
U=https://download.geofabrik.de/australia-oceania/australia-latest.osm.pbf
F="$D/map.osm.pbf.part"; N="$D/places.new.bin"; SEEN="$D/map.seen"
exec 9>"$D/.places.lock"; flock -n 9 || { echo "Another refresh is running"; exit 0; }
trap 'rm -f "$F" "$N" "$D/places.new.part"' EXIT

newer=(); [[ -f "$SEEN" && -f "$D/places.bin" ]] && newer=(-z "$SEEN")
curl -fsSL --retry 3 --retry-delay 20 -R "${newer[@]}" -o "$F" "$U"
[[ -s "$F" ]] || { echo "No newer map"; exit 0; }
[[ "$(curl -fsSL --retry 3 "$U.md5" | cut -d' ' -f1)" == "$(md5sum "$F" | cut -d' ' -f1)" ]] || { echo "The download is damaged" >&2; exit 1; }

extra=(); [[ -f "$D/enrich.tsv" ]] && extra=(--extra "$D/enrich.tsv")
"$G" --data "$D/geoau.bin" places --from "$F" "${extra[@]}" --out "$N" --release "$(date -u -r "$F" '+%-d %B %Y')"
if [[ -f "$D/places.bin" ]]; then
  old=$(stat -c %s "$D/places.bin"); new=$(stat -c %s "$N")
  (( new * 10 > old * 9 )) || { echo "The new file is over 10% smaller ($new against $old bytes)" >&2; exit 1; }
fi
# The check above allows many small losses in a row, so there is a floor as well.
least="${GEOAU_LEAST:-400000}"; n=$("$G" --data "$D/geoau.bin" --places "$N" list-places | wc -l)
(( n >= least )) || { echo "The new file has only $n places; at least $least are expected" >&2; exit 1; }
while IFS='|' read -r q want; do
  got=$("$G" --data "$D/geoau.bin" --places "$N" search "$q")
  grep -qF "$want" <<<"$got" || { echo "'$q' no longer finds '$want'" >&2; exit 1; }
done <<'Q'
Melbourne Central Station|Melbourne Central Station, Melbourne
Sydney Opera House|Sydney Opera House, Sydney
Coles in Tunstall Square|Coles, Doncaster East
Brisbane Airport|"airport"
Q

rm -f "$D/places.bin.prev"
if [[ -f "$D/places.bin" ]]; then cp -p "$D/places.bin" "$D/places.bin.prev"; fi
mv "$N" "$D/places.bin"
up() { systemctl --user restart geoau && curl -fsS --retry 20 --retry-delay 1 --retry-all-errors "$GEOAU_URL/healthz" 2>/dev/null; }
if [[ -n "${GEOAU_URL:-}" ]] && ! up; then
  echo "The server did not start with the new landmarks; putting the old ones back" >&2
  if [[ -f "$D/places.bin.prev" ]]; then mv "$D/places.bin.prev" "$D/places.bin"; else rm -f "$D/places.bin"; fi
  up; exit 1
fi
touch -r "$F" "$SEEN"
echo; echo "Landmarks updated to the map of $(date -u -r "$SEEN" '+%-d %B %Y')"
