#!/usr/bin/env bash
# Download the current OpenStreetMap extract for Australia and rebuild data/places.bin.
# Leaves the old file in place if the download is damaged or the result looks wrong.
set -euo pipefail
cd "$(dirname "$0")/.."
G="${GEOAU:-target/release/geoau}"
U=https://download.geofabrik.de/australia-oceania/australia-latest.osm.pbf
F=data/australia.osm.pbf
curl -fsSL --retry 3 -o "$F.new" -z "$F" -R "$U"
if [[ ! -s "$F.new" ]]; then echo "No newer map"; exit 0; fi
[[ "$(curl -fsSL "$U.md5" | cut -d' ' -f1)" == "$(md5sum "$F.new" | cut -d' ' -f1)" ]] || { echo "The download is damaged" >&2; rm -f "$F.new"; exit 1; }
"$G" places --from "$F.new" --out data/places.new.bin --release "$(date -r "$F.new" '+%-d %B %Y')"
if [[ -f data/places.bin ]]; then
  old=$(stat -c %s data/places.bin); new=$(stat -c %s data/places.new.bin)
  (( new * 10 > old * 9 )) || { echo "The new file is over 10% smaller ($new against $old bytes); keeping the old one" >&2; exit 1; }
fi
mv "$F.new" "$F"
mv data/places.new.bin data/places.bin
echo "Landmarks rebuilt. Restart the server to use them."
