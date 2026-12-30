#!/usr/bin/env python3
"""Works out what changed between past G-NAF releases, for `geoau past` to load.

Past releases come from the columnar copies published with gnaf-loader (https://github.com/minus34/gnaf-loader). Each is
fetched, compared with the one before and discarded, so about 1 GB of disk is enough. Each comparison is one file in the
folder given; one that is already there is not made again. Needs duckdb.

    scripts/past.py data/hist [FIRST [LAST]]        releases as 2021-05
"""
import collections, os, re, sys, time
import duckdb

# November 2022 has no columnar copy, so August 2022 is compared with February 2023.
RELEASES = [f"{y}-{m}" for y in range(2021, 2027) for m in ("02", "05", "08", "11") if f"{y}-{m}" >= "2021-05" and f"{y}-{m}" != "2022-11"]
BASE = "s3://minus34.com/opendata/geoscape-"
FIELDS = "building_name lot_number flat_number level_number number_first number_last street_name street_type street_suffix locality_name postcode legal_parcel_id geocode_type".split()
STATES = ["GAACT", "GANSW", "GANT_", "GAOT_", "GAQLD", "GASA_", "GATAS", "GAVIC", "GAWA_"]


def files(c, r, table):
    base = BASE + r.replace("-", "")
    for kind in ("geoparquet", "parquet"):
        f = [x[0] for x in c.execute(f"SELECT file FROM glob('{base}/{kind}/{table}/*.parquet')").fetchall()]
        if f:
            # Some folders hold the same table twice, written by two runs.
            runs = collections.defaultdict(list)
            for x in f:
                runs[re.search(r"part-\d+-([0-9a-f-]{36})", x).group(1)].append(x)
            return max(runs.values(), key=len)
    return [f"{base}/geoparquet/{table}.parquet"]


def fetch(c, r, out):
    one = lambda t: f"SELECT gnaf_pid AS id,{','.join(FIELDS)},CAST(latitude AS DOUBLE) lat,CAST(longitude AS DOUBLE) lon FROM read_parquet({files(c, r, t)})"
    c.execute(f"COPY ({one('address_principals')} UNION ALL {one('address_aliases')}) TO '{out}.part' (FORMAT parquet, COMPRESSION zstd)")
    n, d = c.execute(f"SELECT count(*),count(DISTINCT id) FROM read_parquet('{out}.part')").fetchone()
    assert n == d and n > 13_000_000, f"{r}: {n} rows, {d} ids"
    os.rename(out + ".part", out)
    return n


def compare(c, a, b, was, now, out):
    text = lambda t, f: f"coalesce({t}.{f},'')"
    far = "sqrt(pow((o.lat-n.lat)*111195,2)+pow((o.lon-n.lon)*111195*cos(radians(o.lat)),2))>1"
    differs = " OR ".join(f"{text('o', f)}<>{text('n', f)}" for f in FIELDS)
    cols = ",".join(f"{text(t, f)}" for t in "on" for f in FIELDS + ["lat", "lon"]).replace("coalesce(o.lat,'')", "o.lat").replace("coalesce(o.lon,'')", "o.lon").replace("coalesce(n.lat,'')", "n.lat").replace("coalesce(n.lon,'')", "n.lon")
    n = 0
    for i, s in enumerate(STATES):
        n += c.execute(f"""COPY (SELECT '{now}','{was}',coalesce(o.id,n.id),(o.id IS NOT NULL)::INT,(n.id IS NOT NULL)::INT,{cols}
            FROM (FROM '{a}' WHERE id[1:5]='{s}') o FULL JOIN (FROM '{b}' WHERE id[1:5]='{s}') n USING(id)
            WHERE o.id IS NULL OR n.id IS NULL OR {far} OR {differs} ORDER BY 3)
            TO '{out}.{i}' (FORMAT csv, DELIMITER '\t', HEADER false, QUOTE '', ESCAPE '', NULLSTR '', COMPRESSION gzip)""").fetchone()[0]
    with open(out + ".part", "wb") as w:  # gzip files may simply follow one another
        for i in range(len(STATES)):
            with open(f"{out}.{i}", "rb") as r:
                w.write(r.read())
            os.remove(f"{out}.{i}")
    os.rename(out + ".part", out)
    return n


def main():
    d = sys.argv[1]
    first, last = (sys.argv[2:] + ["2021-05", "2026-11"][len(sys.argv) - 2:])[:2]
    want = [r for r in RELEASES if first <= r <= last]
    c = duckdb.connect()
    c.execute(f"INSTALL httpfs; LOAD httpfs; SET s3_region='ap-southeast-2'; SET memory_limit='2500MB'; SET threads=3; SET preserve_insertion_order=false; SET temp_directory='{d}/tmp'")
    whole = lambda r: f"{d}/{r}.parquet"
    for was, now in zip(want, want[1:]):
        out = f"{d}/{now}.tsv.gz"
        if not os.path.exists(out):
            for r in (was, now):
                if not os.path.exists(whole(r)):
                    t = time.time()
                    for k in (5, 20, None):
                        try:
                            print(f"{r}: {fetch(c, r, whole(r))} addresses, {time.time() - t:.0f}s", flush=True)
                            break
                        except (duckdb.HTTPException, duckdb.IOException):
                            if k is None:
                                raise
                            time.sleep(k)
            t = time.time()
            print(f"{was} to {now}: {compare(c, whole(was), whole(now), was, now, out)} differ, {time.time() - t:.0f}s", flush=True)
        if os.path.exists(whole(was)):
            os.remove(whole(was))


main()
