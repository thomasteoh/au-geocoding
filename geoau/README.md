# geoau

Australian address search from one program and one data file. It finds addresses, streets, suburbs, postcodes and intersections, completes them as you type, looks up coordinates, and processes CSV files.

- `src/` is the server and builder. `site/` is the website and docs, compiled into the program.
- `docs/design.md` explains the design, with the measurements behind it.
- `bench/` holds the lookup and storage experiments, and a load tester.
- `scripts/smoke.py` tests every endpoint and page of a running server. `scripts/compare.py` compares results with the older geocoder.

```
cargo build --release
target/release/geoau build --from gnaf.db --out data/geoau.bin --release "G-NAF November 2026"
target/release/geoau serve
```

Then open http://127.0.0.1:8080. Setup, keys and monitoring are in `site/docs/running.md`.

After changing how matching works, run `geoau check --contract 3000`, `geoau check --golden tests/unsure.tsv`, `geoau check --sample 10000` and `geoau check --golden FILE` and compare with `docs/design.md`.
