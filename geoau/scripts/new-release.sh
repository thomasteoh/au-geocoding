#!/usr/bin/env bash
# Build a new G-NAF release, record what changed since the current one, and put it in place.
#   scripts/new-release.sh gnaf.db "path/to/Standard" "G-NAF February 2027"
set -euo pipefail
cd "$(dirname "$0")/.."
G="${GEOAU:-target/release/geoau}"; D="${GEOAU_DIR:-data}"
from="$1"; links="$2"; name="$3"
"$G" build --from "$from" --links "$links" --out "$D/geoau.new.bin" --release "$name"
# Work on a copy, so a failure leaves the recorded history alone.
if [[ -f "$D/history.db" ]]; then cp "$D/history.db" "$D/history.new.db"; else rm -f "$D/history.new.db"; fi
"$G" --history "$D/history.new.db" compare --old "$D/geoau.bin" --new "$D/geoau.new.bin"
mv "$D/geoau.bin" "$D/geoau.before-$(date +%Y%m%d-%H%M%S).bin"
mv "$D/geoau.new.bin" "$D/geoau.bin"
mv "$D/history.new.db" "$D/history.db"
echo "Done. Restart the server to use it."
