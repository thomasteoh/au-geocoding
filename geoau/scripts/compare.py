"""Head to head with the old geocoder: compare.py queries.tsv OLD_URL OLD_KEYFILE NEW_URL NEW_KEYFILE"""
import collections, concurrent.futures as cf, json, math, sys, time, urllib.error, urllib.parse, urllib.request
f, OU, OK, NU, NK = sys.argv[1:]; OK = open(OK).read().strip(); NK = open(NK).read().strip()
rows = [l.rstrip("\n").split("\t") for l in open(f)]; rows = [r for r in rows if r[1] != "number does not exist"]
def m(r, p): return math.hypot((float(r[3]) - p["lat"]) * 111320, (float(r[4]) - p["lon"]) * 111320 * math.cos(math.radians(float(r[3]))))
def old(r):
    for _ in range(60):
        t = time.time()
        try:
            d = json.load(urllib.request.urlopen(urllib.request.Request(OU + "/geocode", json.dumps({"query": r[0], "limit": 5}).encode(), {"content-type": "application/json", "X-Api-Key": OK}), timeout=30)); c = d.get("candidates") or []
            return bool(c) and m(r, c[0]["point"]) < 50, time.time() - t, c[0]["text"] if c else "nothing"
        except urllib.error.HTTPError as e:
            if e.code != 429: return False, time.time() - t, f"HTTP {e.code}"
            time.sleep(.5)
        except Exception as e: return False, time.time() - t, str(e)
    return False, 0, "429"
def new(r):
    t = time.time(); d = json.load(urllib.request.urlopen(urllib.request.Request(NU + "/v1/search?" + urllib.parse.urlencode({"q": r[0], "log": "false"}), headers={"X-API-Key": NK}))); c = d["results"]
    return bool(c) and m(r, c[0]["location"]) < 50, time.time() - t, c[0]["address"] if c else "nothing"
with cf.ThreadPoolExecutor(3) as ex: O = list(ex.map(old, rows))
N = [new(r) for r in rows]; g = collections.OrderedDict()
for r, o, n in zip(rows, O, N): x = g.setdefault(r[1], [0, 0, 0]); x[0] += 1; x[1] += o[0]; x[2] += n[0]
print(f"{'query style':<34}{'old':>7}{'new':>7}")
for k, x in g.items(): print(f"{k:<34}{100*x[1]/x[0]:>6.1f}%{100*x[2]/x[0]:>6.1f}%")
print(f"{'all ' + str(len(rows)):<34}{100*sum(o[0] for o in O)/len(O):>6.1f}%{100*sum(n[0] for n in N)/len(N):>6.1f}%")
q = lambda v, p: 1000 * sorted(v)[int(len(v) * p)]
print("ms p50/p99: old %.0f/%.0f  new %.1f/%.1f" % (q([o[1] for o in O], .5), q([o[1] for o in O], .99), q([n[1] for n in N], .5), q([n[1] for n in N], .99)))
print("old right, new wrong:"); [print("  ", r[0], "|", r[2], "| new:", n[2]) for r, o, n in zip(rows, O, N) if o[0] and not n[0]]
