#!/usr/bin/env bash
# Records how landmarks changed between past maps, in past.db. Geofabrik keeps the map of each 1 January.
# Run after `geoau past`, which starts that file afresh. The last map compared is the current one, given as a file.
#   scripts/past-places.sh GEOAU DATA_DIR WORK_DIR CURRENT.osm.pbf "28 December 2026" [FIRST_YEAR]
set -euo pipefail
geoau=$1 data=$2 work=$3 now=$4 day=$5 first=${6:-2014}
from=https://download.geofabrik.de/australia-oceania
build() { "$geoau" --dir "$data" places --from "$1" --out "$2" --release "$3" 2>&1 | tail -1; }
old=
for y in $(seq "$first" "${day##* }"); do
  bin=$work/places-$y.bin
  if [ ! -e "$bin" ]; then
    map=$work/map-$y.osm.pbf
    curl -fsSL --retry 3 -A geoau -o "$map" "$from/australia-${y:2}0101.osm.pbf"
    # The oldest maps have no checksum; those are only read in full.
    sum=$(curl -fsSL --retry 3 -A geoau "$from/australia-${y:2}0101.osm.pbf.md5" 2>/dev/null | cut -d' ' -f1 || true)
    [ -z "$sum" ] || [ "$sum" = "$(md5sum "$map" | cut -d' ' -f1)" ] || { echo "map-$y is damaged" >&2; exit 1; }
    build "$map" "$bin" "1 January $y"
    rm "$map"
  fi
done
build "$now" "$work/places-now.bin" "$day"
for bin in $(seq -f "$work/places-%g.bin" "$first" "${day##* }") "$work/places-now.bin"; do
  [ -z "$old" ] || "$geoau" past-places --old "$old" --new "$bin" --out "$data/past.db"
  old=$bin
done
