#!/usr/bin/env python3
"""Runs the landmark searches in tests/landmarks.tsv against a server: scripts/landmarks.py URL KEY [-v]"""
import json, os, sys, urllib.parse, urllib.request
url, key = sys.argv[1:3]
cases = [l.rstrip("\n").split("\t") for l in open(os.path.join(os.path.dirname(__file__), "../tests/landmarks.tsv"))]
ok = 0
for q, want in cases:
    r = urllib.request.Request(f"{url}/v1/search?" + urllib.parse.urlencode({"q": q, "limit": 5}), headers={"x-api-key": key})
    a = json.load(urllib.request.urlopen(r, timeout=30))
    name, kind = want.split("|")
    top = (a["results"] or [{}])[0]
    good = name.lower() in top.get("address", "").lower() and kind in top.get("category", kind and "-")
    ok += good
    if not good or "-v" in sys.argv:
        print("ok " if good else "BAD", q, "->", a["status"], top.get("address"), top.get("category"), top.get("confidence"), top.get("notes", ""))
print(ok, "of", len(cases))
sys.exit(ok < len(cases))
