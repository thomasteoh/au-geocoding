#!/usr/bin/env python3
"""Gathers facts about landmarks from other open data into one file that `geoau places --extra` lays over the map.

    geoau --places data/new/base.bin list-places > data/new/base.tsv
    scripts/enrich.py data/new/base.tsv data/overture/au.duckdb data/gov data/enrich.tsv

A one-off run: the output is kept and reapplied each time the map is refreshed. Needs duckdb, numpy and rapidfuzz.
What each source is, who publishes it, its licence and its dates are in docs/sources.md.
"""
import csv, json, math, re, sys
from collections import defaultdict
from multiprocessing import get_context
import duckdb, numpy as np
from rapidfuzz import fuzz

# Best first. Only the first three are current enough to add places; the others only give addresses to places the map has.
SOURCES = [
    ("vic_schools", "Victorian Department of Education, October 2026"),
    ("nsw_schools", "NSW Department of Education, October 2026"),
    ("aged_care", "Department of Health, Disability and Ageing, June 2026"),
    ("overture", "Overture Maps, December 2026"),
    ("nsw_liquor", "Liquor & Gaming NSW, June 2024"),
    ("ga_facilities", "Geoscience Australia, records from 2018"),
    ("ga_petrol", "Geoscience Australia, records from 2011 to 2022"),
]
ID = {k: i + 1 for i, (k, _) in enumerate(SOURCES)}
STOP = set("the and of pty ltd australia vic victoria nsw qld store shop centre center inc".split())
SHORT = dict(st="saint", ps="primary school", hs="high school", sc="secondary college", mt="mount")
STATES = {"VICTORIA": "VIC", "NEW SOUTH WALES": "NSW", "QUEENSLAND": "QLD", "SOUTH AUSTRALIA": "SA", "WESTERN AUSTRALIA": "WA",
          "TASMANIA": "TAS", "NORTHERN TERRITORY": "NT", "AUSTRALIAN CAPITAL TERRITORY": "ACT"}
CELL = 0.003
# These lists hold one kind of place, so a cafe of a similar name isn't the same thing.
SCHOOL = {"school", "kindergarten", "college"}
SAME_KIND = {
    "vic_schools": SCHOOL, "nsw_schools": SCHOOL,
    "aged_care": {"aged care home", "social facility", "retirement home", "hospital", "medical clinic", "health service", "building", "residential"},
    "ga_facilities": {"police station", "fire station", "ambulance station", "emergency service", "ses station"},
    "ga_petrol": {"petrol station"},
}
# What the map may call an aged care home. The government's list knows better.
VAGUE = {"social facility", "building", "residential", "retirement home"}
# Things a street address says little about.
NOT_AT_AN_ADDRESS = {"mountain", "lake", "bay", "island", "beach", "waterfall", "nature reserve", "national park", "protected area", "artwork",
                     "train station", "camp pitch", "lookout", "pier", "bridge", "ATM", "playground", "sports ground", "car park", "public toilet",
                     "park", "garden", "historic place", "marina", "industrial area", "square"}
# Overture's categories that people look for by name, as the map would tag them.
TAGS = {
    "restaurant": "amenity=restaurant", "casual_eatery": "amenity=restaurant", "fast_food_restaurant": "amenity=fast_food", "cafe": "amenity=cafe",
    "coffee_shop": "amenity=cafe", "bar": "amenity=bar", "brewery": "craft=brewery", "winery": "craft=winery", "distillery": "craft=distillery",
    "gas_station": "amenity=fuel", "pharmacy_and_drug_store": "amenity=pharmacy", "dental_clinic": "amenity=dentist", "hospital": "amenity=hospital",
    "primary_care_or_general_clinic": "amenity=clinic", "bank_or_credit_union": "amenity=bank", "library": "amenity=library",
    "hotel": "tourism=hotel", "museum": "tourism=museum", "art_gallery": "tourism=gallery", "gym": "leisure=fitness_centre",
    "fitness_studio": "leisure=fitness_centre", "movie_theater": "amenity=cinema", "golf_course": "leisure=golf_course",
    "campground": "tourism=caravan_site", "rv_park": "tourism=caravan_site", "shopping_mall": "shop=mall", "department_store": "shop=department_store",
    "food_and_beverage_store": "shop=food", "convenience_store": "shop=convenience", "fashion_and_apparel_store": "shop=clothes",
    "electronics_store": "shop=electronics", "books_music_and_video_store": "shop=books", "sporting_goods_store": "shop=sports",
    "toys_and_games_store": "shop=toys", "flowers_and_gifts_store": "shop=gift", "discount_store": "shop=variety_store",
    "vision_or_eye_care_clinic": "shop=optician", "auto_dealer": "shop=car", "vehicle_parts_store": "shop=car_parts",
    "animal_and_pet_store": "shop=pet", "office_supply_store": "shop=stationery", "arts_crafts_and_hobby_store": "shop=craft",
    "warehouse_club_store": "shop=wholesale", "preschool": "amenity=kindergarten", "christian_place_of_worship": "amenity=place_of_worship",
    "muslim_place_of_worship": "amenity=place_of_worship", "buddhist_place_of_worship": "amenity=place_of_worship",
}


def tokens(s):
    t = re.sub(r"[^a-z0-9 ]", " ", s.lower().replace("&", " and ").replace("'", "").replace("’", "")).split()
    return [y for x in t for y in SHORT.get(x, x).split()]


def core(s):
    t = tokens(s)
    return [x for x in t if x not in STOP] or t


def street(a):
    """The number and street of an address that may lead with a shop, a level or a centre."""
    a = re.sub(r"\s+", " ", a or "").strip()
    m = re.search(r"(\d+\s?[A-Za-z]?(?:\s*[-–]\s*\d+\s?[A-Za-z]?)?\s+[A-Za-z][^,/]*)(?:,.*)?$", a.split("/")[-1])
    return m[1].strip() if m else ""


def place(src, name, lat, lon, addr, sub, state, pc, tag=None, new=False):
    s = street(addr)
    pc = str(pc or "").split(".")[0].strip()
    pc = pc.zfill(4) if pc.isdigit() else ""
    if not name or not s or not lat or not lon:
        return None
    text = f"{s}, {'' if pc and src == 'overture' else (sub or '').strip()} {state or ''} {pc}"
    return (src, re.sub(r"\s+", " ", name).strip(), float(lat), float(lon), re.sub(r"\s+", " ", text).strip(), tag, new)


def nice(s):
    return re.sub(r"[A-Za-z]+('[a-z]+)?", lambda m: m[0].capitalize(), s) if s.isupper() else s


def load(overture, gov):
    for r in csv.DictReader(open(f"{gov}/vic_schools.csv", encoding="cp1252")):
        yield place("vic_schools", r["School_Name"], r["Y"], r["X"], r["Address_Line_1"], r["Address_Town"], "VIC", r["Address_Postcode"], "amenity=school", r["School_Status"] == "O")
    for r in csv.DictReader(open(f"{gov}/nsw_schools.csv", encoding="utf-8-sig")):
        yield place("nsw_schools", r["School_name"], r["Latitude"], r["Longitude"], r["Street"], r["Town_suburb"], "NSW", r["Postcode"], "amenity=school", True)
    for r in json.load(open(f"{gov}/aged_homes_0.json")):
        home = r["Program_Type"] == "Residential Care"
        if home or r["Program_Type"] == "MPS Program":
            yield place("aged_care", r["Service_Name"], r["y"], r["x"], r["Address_Line_2"] or r["Address_Line_1"], r["Suburb"], r["State"], r["Postcode"], "amenity=nursing_home", home)
    # Foursquare's records are left out: OpenStreetMap hasn't said that their licence suits its own.
    q = """select n,lat,lon,a,l,r,pc,cat,conf>=.95 and upd[1]>='2025' and coalesce(os,'open')='open' from p
           where src[1]<>'Foursquare' and conf>=.5 and coalesce(os,'open')<>'permanently_closed' and a is not null and n is not null"""
    for n, la, lo, a, l, r, pc, cat, good in duckdb.connect(overture, read_only=True).execute(q).fetchall():
        yield place("overture", n, la, lo, a, l, (r or "").replace("AU-", ""), pc, TAGS.get(cat), good and cat in TAGS)
    for r in csv.DictReader(open(f"{gov}/nsw_liquor.csv", encoding="utf-8-sig", errors="replace")):
        if r["Licence type"].find("limited") < 0 and r["Trading Status"] == "Trading":
            yield place("nsw_liquor", r["Licence name"], r["Latitude"], r["Longitude"], r["Address"], r["Suburb"], "NSW", r["Postcode"])
    for k in ("ambulance", "police", "fire", "rural_fire", "ses"):
        for r in json.load(open(f"{gov}/ga_{k}.json")):
            if (r["distance_to_gnaf"] or 0) <= 60:
                yield place("ga_facilities", r["facility_name"], r["y"], r["x"], r["facility_address"] or r["gnaf_formatted_address"], r["abs_suburb"], STATES.get(r["facility_state"], r["facility_state"]), r["abs_postcode"])
    for r in json.load(open(f"{gov}/ga_petrol.json")):
        if (r["distance_to_gnaf"] or 0) <= 100:
            yield place("ga_petrol", r["station_name"], r["y"], r["x"], r["station_address"], r["station_suburb"], r["station_state"], r["station_postcode"])


def alike(a, b, sub):
    """How well two names agree, out of 100. `a` and `b` are lists of their telling words, `sub` the suburb's."""
    x, y = [w for w in a if w not in sub], [w for w in b if w not in sub]
    if not x or not y:  # "Clifton" alone says nothing about which place in Clifton
        return fuzz.ratio(" ".join(a), " ".join(b)) if not x and not y else 0
    a, b = x, y
    s = max(fuzz.token_sort_ratio(" ".join(a), " ".join(b)), fuzz.ratio("".join(a), "".join(b)))
    x, y = set(a), set(b)
    few = min(x, y, key=len)
    return max(s, 88) if few <= (x & y) and sum(map(len, few)) >= 4 else s


def cells(items, at):
    g = defaultdict(list)
    for i, x in enumerate(items):
        la, lo = at(x)
        g[int(la / CELL), int(lo / CELL)].append(i)
    return g


def metres(a, b, c, d):
    return math.hypot(a - c, (b - d) * math.cos(math.radians(a))) * 111_200


def work(keys):
    out, same = [], set()
    for k in keys:
        near = [j for a in (-1, 0, 1) for b in (-1, 0, 1) for j in GP.get((k[0] + a, k[1] + b), ())]
        for i in GM[k]:
            m = MAP[i]
            best = {}
            for j in near:
                p = PTS[j]
                if p[0] in SAME_KIND and m[2] not in SAME_KIND[p[0]]:
                    continue
                d = metres(m[3], m[4], p[2], p[3])
                if d > 300 + min(m[5], 400):
                    continue
                s = alike(CM[i], CP[j], m[7])
                if s >= 78:
                    same.add(j)  # the map has it already, perhaps by a slightly different name
                s -= d / 20
                if d <= 200 + min(m[5], 150) and s >= 75 and s > best.get(p[0], (0,))[0]:
                    best[p[0]] = (s, j)
            out += [(i, j, s) for s, j in best.values()]
    return out, same


if __name__ == "__main__":
    base, overture, gov, dest = sys.argv[1:]
    MAP = []
    for l in open(base):
        o, n, k, la, lo, reach, st, _, _, _, sub = l.rstrip("\n").split("\t")
        MAP.append((int(o), n, k, int(la) / 1e7, int(lo) / 1e7, int(reach), st, frozenset(tokens(sub))))
    PTS = [p for p in load(overture, gov) if p]
    CM, CP = [core(m[1]) for m in MAP], [core(p[1]) for p in PTS]
    GM, GP = cells(MAP, lambda m: m[3:5]), cells(PTS, lambda p: p[2:4])
    keys = list(GM)
    with get_context("fork").Pool(4) as pool:
        done = pool.map(work, [keys[i::200] for i in range(200)], chunksize=1)
    hits = [h for r in done for h in r[0]]
    used = set().union(*(r[1] for r in done))
    order = {k: i for i, (k, _) in enumerate(SOURCES)}
    hits.sort(key=lambda h: (h[0], order[PTS[h[1]][0]]))
    clean = lambda s: re.sub(r"[\t\r\n]", " ", s)
    count = defaultdict(lambda: [0, 0])
    with open(dest, "w") as f:
        for i, (_, name) in enumerate(SOURCES):
            print("s", i + 1, name, sep="\t", file=f)
        for i, j, _ in hits:
            if MAP[i][2] in NOT_AT_AN_ADDRESS:
                continue
            print("a", MAP[i][0], MAP[i][1], ID[PTS[j][0]], clean(PTS[j][4]), sep="\t", file=f)
            count[PTS[j][0]][0] += 1
        # Each home names one place on the map: the best match, and only a close one.
        home = {}
        for i, j, s in hits:
            if PTS[j][0] == "aged_care" and PTS[j][6] and MAP[i][2] in VAGUE and s >= 78 and s > home.get(j, (0,))[0]:
                home[j] = (s, i)
        for i in sorted({i for _, i in home.values()}):
            print("k", MAP[i][0], MAP[i][1], "amenity", "nursing_home", sep="\t", file=f)
        print(f"{len(home)} mapped places marked as aged care homes")
        seen = defaultdict(list)
        for j, (src, name, la, lo, addr, tag, new) in enumerate(PTS):
            if not new or not tag or j in used or len(name) > 70:
                continue
            key = (" ".join(CP[j]), round(la, 2), round(lo, 2))
            if any(metres(la, lo, *x) < 300 for x in seen[key]):
                continue
            seen[key].append((la, lo))
            print("n", clean(nice(name)), *tag.split("="), f"{la:.7f}", f"{lo:.7f}", ID[src], clean(addr), sep="\t", file=f)
            count[src][1] += 1
    for k, (a, b) in count.items():
        print(f"{k}: {a} addresses for mapped places, {b} places to add")
