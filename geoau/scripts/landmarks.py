#!/usr/bin/env python3
"""Runs the landmark searches in tests/landmarks.tsv: scripts/landmarks.py [v]. Needs a release build and both data files."""
import subprocess,json,sys
r=[l.rstrip('\n').split('\t') for l in open('tests/landmarks.tsv')]
o=subprocess.run(['target/release/geoau','search']+[x[0] for x in r],capture_output=True,text=True).stdout
d=json.JSONDecoder(); i=0; ok=0
for q,w in r:
    while o[i].isspace(): i+=1
    a,i=d.raw_decode(o,i); n,k=w.split('|'); t=(a['results'] or [{}])[0]
    good=n.lower() in t.get('address','').lower() and k in t.get('category',k and '-'); ok+=good
    if not good or len(sys.argv)>1: print('ok ' if good else 'BAD',q,'->',a['status'],t.get('address'),t.get('category'),t.get('confidence'),t.get('notes',''), '' if good else [(x['address'],x.get('category')) for x in a['results'][1:4]])
print(ok,'of',len(r))
sys.exit(ok < len(r))
