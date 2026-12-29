#!/usr/bin/env bash
# Build a new G-NAF release, record what changed since the current one, and put it in place.
#   scripts/new-release.sh gnaf.db "path/to/Standard" "G-NAF February 2027" [--force]
# --force accepts a state losing more than 2% of its addresses.
# It can be stopped at any point and run again: the history goes in first, and a half-done swap is finished on the next run.
set -euo pipefail
cd "$(dirname "$0")/.."
G="${GEOAU:-target/release/geoau}"; D="${GEOAU_DIR:-data}"
exec 9>"$D/.release.lock"; flock -n 9 || { echo "Another release is being built" >&2; exit 1; }

swap() {
  # Both files are complete by now. "ready" says so, and is removed last.
  if [[ -f "$D/history.new.db" ]]; then mv "$D/history.new.db" "$D/history.db"; fi
  if [[ -f "$D/geoau.new.bin" ]]; then
    ln -f "$D/geoau.bin" "$D/geoau.before-$(date +%Y%m%d-%H%M%S).bin"
    mv "$D/geoau.new.bin" "$D/geoau.bin"
  fi
  rm -f "$D/release.ready"
}
if [[ -f "$D/release.ready" ]]; then
  echo "Finishing the release that was interrupted: $(cat "$D/release.ready")"
  swap; echo "Done. Restart the server to use it."; exit 0
fi

from="$1"; links="$2"; name="$3"; force=(); [[ "${4:-}" == --force ]] && force=(--force)
rm -f "$D/geoau.new.bin" "$D/history.new.db"
"$G" build --from "$from" --links "$links" --out "$D/geoau.new.bin" --release "$name"
# Work on a copy, so a failure leaves the recorded history alone.
if [[ -f "$D/history.db" ]]; then cp "$D/history.db" "$D/history.new.db"; fi
"$G" --history "$D/history.new.db" compare --old "$D/geoau.bin" --new "$D/geoau.new.bin" "${force[@]}"
echo "$name" > "$D/release.ready"
swap
echo "Done. Restart the server to use it."
