#!/usr/bin/env python3
"""Checks every endpoint of a running server: scripts/smoke.py http://127.0.0.1:8080 [key]"""
import csv, json, re, sys, time, urllib.error, urllib.parse, urllib.request
B = sys.argv[1]; KEY = sys.argv[2] if len(sys.argv) > 2 else None; fails = 0
def call(path, body=None, ct="application/json", key=KEY, **q):
    u = B + path + ("?" + urllib.parse.urlencode(q) if q else "")
    h = {"Content-Type": ct} if body is not None else {}
    if key: h["Authorization"] = "Bearer " + key
    try: r = urllib.request.urlopen(urllib.request.Request(u, body.encode() if isinstance(body, str) else body, h)); s = r.status
    except urllib.error.HTTPError as e: r = e; s = e.code
    t = r.read().decode(); return s, (json.loads(t) if "json" in r.headers.get("content-type", "") else t)
def check(name, ok, got=""):
    global fails
    if not ok: fails += 1; print("FAIL", name, str(got)[:400])
def first(d): return d["results"][0]
s, d = call("/v1/search", q="36 colins st melborne"); check("typos", first(d)["address"] == "36 Collins Street, Melbourne VIC 3000" and first(d)["confidence"] == "medium", d)
s, d = call("/v1/search", number="36", street="Collins St", suburb="Melbourne", state="VIC"); check("fields", first(d)["confidence"] == "exact", d)
s, d = call("/v1/search", suburb="Richmond", state="VIC"); check("suburb fields", first(d)["type"] == "suburb" and d["status"] == "ok", d)
s, d = call("/v1/search", suburb="Richmond", state="VIC", postcode="3000"); check("postcode conflict", first(d)["match"]["postcode"] == "conflict", d)
s, d = call("/v1/search", q="12 main st"); check("ambiguous", d["status"] == "ambiguous" and len(d["results"]) == 5, d)
s, d = call("/v1/search", q="9999 George St Sydney"); check("no such number", first(d)["type"] == "street" and first(d)["confidence"] == "low", d)
s, d = call("/v1/search", q="GAVIC721913225"); check("id as text", first(d)["parts"]["number"] == "36", d)
s, d = call("/v1/search", q="EB Games Doncaster"); check("street address and source", first(d).get("street_address") == "619 Doncaster Road, Doncaster VIC 3108" and "Overture" in first(d).get("address_source", "") and "osm_id" not in first(d), d)
s, d = call("/v1/search", q="zzzz qqqq"); check("nothing", s == 200 and d["status"] == "not_found" and d["results"] == [], d)
s, d = call("/v1/search", q="36 Collins St Melbourne", format="geojson"); check("geojson", d["features"][0]["geometry"]["coordinates"][0] > 100, d)
for q in ["Unit 3, ", "/", "-", ",", "3/", "LOT", "🏠 12 Smith St", "a" * 299, "' OR 1=1 --", "0", "cnr & st", "and", "1 2 3 4 5 6 7 8 9", "VIC", "The", "unit unit unit"]:
    s, d = call("/v1/search", q=q); check("odd input " + q[:12], s in (200, 400), (s, d))
    s, d = call("/v1/suggest", q=q); check("odd suggest " + q[:12], s == 200, (s, d))
for p, q in [("/v1/search", {}), ("/v1/search", {"q": "x", "limt": 3}), ("/v1/search", {"q": "x", "limit": 99}), ("/v1/search", {"q": "x", "street": "y"}), ("/v1/search", {"q": "x" * 301}), ("/v1/reverse", {"lat": "-37"}), ("/v1/reverse", {"lat": "nan", "lon": "145"}), ("/v1/suburbs", {"q": "a", "state": "ZZ"})]:
    s, d = call(p, **q); check(f"refuses {p} {q}", s == 400 and d["error"]["code"] == "bad_request", (s, d))
s, d = call("/v1/suggest", q="10 smith st coll"); check("suggest", first(d)["address"].startswith("10 Smith Street, Collingwood"), d)
s, d = call("/v1/suggest", q="10 smith st"); check("exact numbers first", all(r["parts"]["number"].startswith("10") for r in d["results"]), d)
s, d = call("/v1/reverse", lat=-37.8136295, lon=144.9720833, limit=3); check("reverse", len(d["results"]) == 3 and first(d)["distance_m"] < 1, d)
s, d = call("/v1/reverse", lat=-29.033, lon=167.95); check("Norfolk Island", d["results"] and first(d)["parts"]["state"] == "OT", d)
s, d = call("/v1/reverse", lat=0, lon=0); check("reverse at sea", s == 200 and d["status"] == "not_found", d)
s, d = call("/v1/address/gavic721913225"); check("by id", s == 200 and d["parts"]["number"] == "36", d)
s, d = call("/v1/search", q="93 Hannan Cres Ainslie ACT"); check("retired", first(d).get("retired") and first(d)["confidence"] == "medium" and first(d)["notes"], d)
s, d = call("/v1/suggest", q="93 hannan cres ainslie"); check("retired not suggested", not any(r.get("retired") for r in d["results"]), d)
s, d = call("/v1/address/GAVIC000000000"); check("unknown id", s == 404, d)
s, d = call("/v1/address/GAVIC719511637/history"); check("history", [v["to"] is None for v in d["versions"]] == [False, False, True] and d["current"]["id"] == "GAVIC719974930", d)
s, d = call("/v1/search", q="10 Autumn Views Drive, Romsey VIC"); check("renamed address", first(d)["address"].startswith("19 Maple Drive") and first(d)["former_id"] == "GAVIC719511637", d)
s, d = call("/v1/changes", since="2026-08", state="VIC", type="retired,moved", limit=1000); check("changes", len(d["results"]) == 1000 and {r["type"] for r in d["results"]} <= {"retired", "moved"} and "recorded_from" not in d, str(d)[:300])
n, ids = 0, set(); a = 0
while a is not None: s, d = call("/v1/changes", since="2026-08", type="retired", limit=1000, after=a); ids |= {r["id"] for r in d["results"]}; n += len(d["results"]); a = d["next"]
s, r = call("/v1/releases"); check("paging", n == len(ids) == r["releases"][0]["changes"]["retired"], (n, len(ids), r)); check("incomplete states named", "NSW" in call("/v1/changes", since="2015-01")[1]["recorded_from"])
for q in [{}, {"since": "2026"}, {"since": "2026-13"}, {"since": "2026-08", "type": "x"}, {"since": "2026-08", "state": "ZZ"}]: check(f"refuses changes {q}", call("/v1/changes", **q)[0] == 400)
i = "GAACT714850593"
s, d = call(f"/v1/address/{i}", at="2026-05"); check("as at a date", d["listed"] and d["release"] == "2026-05" and d["address"].startswith("35 Sandford"), d)
check("before the records", call(f"/v1/address/{i}", at="2019-01")[0] == 400); check("bad date", call(f"/v1/address/{i}", at="x")[0] == 400)
s, d = call("/v1/recheck", json.dumps([{"id": i, "since": "2026-05"}, {"id": i}, {"id": "GAVIC719511637"}, {"id": "zz"}])); check("recheck", [x["status"] for x in d["results"]] == ["changed", "same", "replaced", "unknown"] and d["results"][0]["distance_m"] > 100, d)
check("refuses recheck", call("/v1/recheck", '{"id":1}')[0] == 400)
s, d = call("/v1/changes", since="2014-01", of="landmarks", limit=5); check("landmark changes", len(d["results"]) == 5 and "map" in d["results"][0], d)
s, d = call("/v1/search", q="Melbourne Central Station"); o = first(d)["osm_id"]; s, h = call(f"/v1/landmark/{o}/history"); check("landmark history", s == 200 and h["current"]["osm_id"] == o, h)
check("unknown landmark", call("/v1/landmark/node/1/history")[0] == 404)
s, d = call("/v1/search", q="Coles in Tunstall Square"); check("landmark", first(d)["type"] == "place" and first(d)["category"] == "supermarket" and "Doncaster East" in first(d)["address"], d)
s, d = call("/v1/search", q="Coles in Tunstall Square", places="false"); check("places off", all(r["type"] != "place" for r in d["results"]), d)
s, d = call("/v1/suggest", q="melbourne central st"); check("suggest a landmark", first(d)["category"] == "train station", d)
s, d = call("/v1/batch", json.dumps(["Sydney Opera House"])); check("landmark in a batch", d["results"][0]["result"]["type"] == "place", d)
s, d = call("/v1/suburbs", q="3121"); check("postcode's suburbs", {r["parts"]["suburb"] for r in d["results"]} >= {"Richmond", "Cremorne", "Burnley"}, d)
s, d = call("/v1/suburbs", q="richmond", state="Victoria"); check("suburb in state", first(d)["address"] == "Richmond VIC 3121", d)
s, d = call("/v1/batch", json.dumps(["36 Collins St Melbourne", {"ref": 7, "street": "10 Smith St", "suburb": "Collingwood"}, {"postcode": 3121}, 5, ""])); r = d["results"]
check("batch", [x["status"] for x in r] == ["ok", "ok", "ok", "error", "error"] and r[1]["ref"] == 7, d)
s, d = call("/v1/batch", "\ufeffName,Address,Suburb,Postcode\nA,\"36 Collins St\",Melbourne,3000\nB,nowhere,,\nC\n", "text/csv"); L = d.splitlines(); W = {len(x) for x in csv.reader(L)}
check("csv", len(L) == 4 and L[0].endswith("geoau_notes") and "exact" in L[1] and "VIC 3000" in L[1] and len(W) == 1, d)
check("csv without address", call("/v1/batch", "a,b\n1,2\n", "text/csv")[0] == 400)
check("bad json", call("/v1/batch", "{")[0] == 400)
need = call("/v1/search", key=None, q="x")[0] == 401
check("rows without a key", call("/v1/batch", json.dumps(["x"] * 101), key=None)[0] == (401 if need else 413))
if need:
    def site(p, how="same-origin", **q):
        u = B + p + "?" + urllib.parse.urlencode(q)
        try: return urllib.request.urlopen(urllib.request.Request(u, headers={"Sec-Fetch-Site": how})).status
        except urllib.error.HTTPError as e: return e.code
    check("site search", site("/v1/search", q="36 Collins St Melbourne") == 200); check("site suggest", site("/v1/suggest", q="36 coll") == 200)
    check("site only", site("/v1/suburbs", q="3121") == 401 and site("/v1/search", "cross-site", q="x") == 401)
check("bad key", call("/v1/search", key="nope", q="x")[0] == 401)
check("feedback", call("/v1/feedback", json.dumps({"query": "smoke test", "expected": "ok"}))[0] == 202)
check("no such endpoint", call("/v1/nope")[0] == 404)
check("health", call("/healthz")[1]["status"] == "ok"); check("metrics", "geoau_requests_total" in call("/metrics")[1])
spec = call("/openapi.json")[1]; check("spec", len(spec["paths"]) == 12)
home = call("/")[1]; seen, todo = set(), {"/", "/docs"}
while todo:
    p = todo.pop(); seen.add(p); s, t = call(p); check("page " + p, s == 200, s)
    if isinstance(t, str): check("placeholders " + p, "{{" not in t, p); todo |= {h for h in re.findall(r'href="(/[^"#]*)"', t)} - seen
print(f"{len(seen)} pages and files linked"); 
if KEY and not need:
    time.sleep(1); t = time.time(); s = [call("/v1/search", key=None, q="x")[0] for _ in range(120)]; check("rate limit", 429 in s, s)
print("all passed" if not fails else f"{fails} failed"); sys.exit(bool(fails))
