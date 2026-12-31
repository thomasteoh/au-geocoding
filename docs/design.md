# geoau design

Measured on 29 December 2026 on a 6-core AMD EPYC server with 11 GB of memory. The data was G-NAF November 2026.

## The design in short

1. All data sits in one 1.1 GB file of sorted arrays, mapped into memory. There is no database engine.
2. The builder groups houses by street and sorts them by number, so finding a house is one binary search in a small range.
3. The search doesn't parse the text first. It tries each way of splitting the words into street and suburb, looks each one up, and scores what it finds. The reading with the fewest corrections wins. This is only affordable because a lookup takes about a microsecond.
4. The score decides the confidence. A close second answer somewhere else makes the result ambiguous.

## Which lookup is fastest

Every option ran the same queries against the same 15.98 million addresses. "Right" was 100% unless shown.

### Exact street and number

| Option | Size | p50 | p99 | Lookups a second, 6 threads |
|---|---|---|---|---|
| Hash for the suburb, then its streets | 11 MB | 0.9 us | 1.9 us | 4.1 million |
| Hash maps throughout | 22 MB | 1.1 us | 2.0 us | 4.7 million |
| FST (compressed automaton) | 6 MB | 1.5 us | 2.7 us | 3.0 million |
| Sorted arrays with binary search | 11 MB | 2.9 us | 5.4 us | 2.6 million |
| SQLite, one row per street | 510 MB with addresses | 12.6 us | 54.6 us | 0.3 million |

geoau uses sorted arrays. A hash saves 2 us of a search that takes about 80, and would have to be built at startup.

### Misspelt street, suburb unknown

| Option | Size | p50 | p99 | Right |
|---|---|---|---|---|
| Deletion index | 9 MB | 2.8 us | 15 us | 100% |
| FST with Levenshtein automaton, 1 edit | 0.7 MB | 177 us | 354 us | 80.9%, as it counts swapped letters as 2 edits |
| Trigram index | 5 MB | 215 us | 679 us | 99.9% |
| Tantivy, suburb known | 11 MB | 523 us | 881 us | 100% |
| FST with Levenshtein automaton, 2 edits | 0.7 MB | 1,278 us | 2,798 us | 100% |
| Compare with every name | 0 | 1,298 us | 3,879 us | 100% |

The deletion index won. It stores a hash of each name with each letter removed. A misspelt name shares at least one of those hashes with the right name.

### Autocomplete, 8 busiest matches

| Option | Size | p50 | p99 |
|---|---|---|---|
| Sorted list with a range-maximum tree | 28 MB | 6.2 us | 20 us |
| Sorted list, scan the matches | 22 MB | 5.2 us | 51 us |
| SQLite | 24 MB | 27 us | 4,068 us |
| FST | 15 MB | 40 us | 31,141 us |

The tree is slower for long prefixes and much faster for one or two letters, which is where the worst cases are.

### Nearest address

| Option | Size | p50 | p99 | p99, remote points |
|---|---|---|---|---|
| k-d tree stored as an array | 89 MB | 1.2 us | 2.4 us | 150 us |
| Packed Hilbert R-tree | 239 MB | 2.8 us | 6.6 us | not run |
| Fixed grid | 120 MB | 3.3 us | 5.8 us | 2,611 us |

### Rows, columns and memory mapping

| Option | p50 | p99 |
|---|---|---|
| Rows in memory | 0.62 us | 1.35 us |
| Rows in a mapped file | 0.66 us | 1.42 us |
| Columns in memory | 0.83 us | 1.67 us |

Mapping costs almost nothing. The operating system can drop pages under pressure and share them between processes, so geoau maps the file.

## Results

| | Previous Go services | geoau |
|---|---|---|
| Data on disk | 13.1 GB | 1.1 GB |
| Current addresses | 15.98 million | 15.98 million |
| Retired addresses, marked as retired | none | 1.06 million |
| Searches a second | about 25 | about 22,000 over HTTP |
| Search time, p50 and p99 | 101 and 1,176 ms | 0.6 and 1.4 ms |
| Right within 50 m, same 1,012 queries | 94.6% | 98.6% |

The previous services left out the 1.06 million addresses G-NAF has retired. geoau finds them and marks them as retired.

`geoau check --sample 10000` ran 120,000 searches in 12 styles, including misspellings, missing parts and wrong postcodes. The first answer was right for 99.83%. One answer was marked `exact` or `high` and was wrong, where the misspelling made another real street name.

The reference set scored 143 of 148. In the other five, the expected answer was written for the older data, which lacked some lots and street suffixes.

## What these numbers don't show

Sampled queries start from G-NAF, so they have no addresses that G-NAF lacks and only the mistakes we thought to make. Real queries will be harder. The difficult search log is there to find out how much.

A set of 500 reference addresses had their street types removed and other damage done. 444 came back right first time and 10 more were in the list. Most of the rest name no street at all, such as "133 Warragul VIC".

## Known gaps

- PO box postcodes outside Victoria are missing, and only five in Victoria are present.
- About 98,000 streets marked unconfirmed in G-NAF, and those with no point, are left out when they have no addresses.
- `/v1/changes` compares each release with the one before, so a point that drifts by under 1 m each time is never reported.
- A failed backup or landmark refresh shows in `/healthz` and `/metrics`, but geoau sends no alert itself. Daily backups stay on the same machine unless they are copied elsewhere.
- data.gov.au blocks some networks, including the server this was built on. The request for the latest release was tested only against a made-up reply.
- Corners are found from houses, not road lines. Two parallel streets a short block apart can still be called a corner with high confidence.
- Suburb answers have a point and a box, and no boundary.
- Census areas and council areas are not returned. Both need more source data.

## How it is checked

A formal proof would show that the code matches a specification. The hard part here is the specification: whether a misspelling means one street or another is a judgement, and no proof covers it. So the parts that are exact are checked exhaustively, and the judgement is held to rules.

- **The data file.** `geoau verify` checks every row for what the search assumes: tables are sorted, indexes point at something, every street can be reached, text is UTF-8, and the typo index equals one built afresh. It takes under a second, and `geoau build` refuses to finish without it.
- **Small algorithms.** Unit tests try every pair of 364 short words against a second, plain implementation of edit distance, and confirm that the typo index finds a word exactly when it is one edit away. Nearest-address search is compared with a full scan.
- **Answers.** `geoau check --contract 3000` takes real addresses and changes them: a letter, range, level, unit or direction that isn't there, extra words, another state's postcode, other case and spacing. A difference must show in the notes and lower the confidence. Spelling that means nothing must change nothing.
- **Known failures.** `geoau check --golden tests/unsure.tsv` holds searches that must never get a confident answer.
- **Releases.** `geoau build` stops when addresses have no point or an unreadable confidence. `geoau hydrate` stops when a state is missing or loses more than 2% of its addresses. It can be interrupted anywhere and run again.

In the code, `Match::differs` records a difference together with the best confidence it allows, so a note can't be forgotten while the confidence stays high.

## Image and data

The image holds one program on a base with no shell. Data is in one folder outside it, so a new program and new data never depend on each other.

- **The source is read as published.** `src/gnaf.rs` reads the G-NAF zip without unpacking it, and finds columns by name. The result was byte for byte the same as the file built through the previous services' 12 GB SQLite copy, and took 68 seconds instead of about 150.
- **The server reloads itself.** It looks at the data files every 5 seconds. When they change it opens the new ones, and only if that works does it finish its current requests and start again in the same process. The listening socket stays open, so callers wait and are not refused. Under load, 14,305 searches across a reload all succeeded, and the slowest took 2.2 seconds. A damaged file is logged and ignored.
- **Loading is safe to stop.** New files are built under other names. Once they are complete, `hydrate.ready` is written, and the next run finishes the move if this one doesn't.
- **A backup ends with its manifest.** One that was cut short has none, and is refused. SQLite makes the database copies, so a backup is consistent while the server writes.

## Landmarks

OpenStreetMap places are in their own file, `places.bin` (74 MB, about 523,000 places), so they can be rebuilt without touching addresses, and so the two licences stay apart. Reading the 985 MB Australian extract takes about 20 seconds.

Each name is split into words, and each word lists the names that use it. The words for a place's kind ("station", "supermarket") are indexed with its name. A query is read as a whole name, and as every split into something and where it is. The "where" is itself looked up as a landmark or an address. Penalties are on the address scale, so the better reading wins. Rank comes from the kind of place, its size and whether it has a Wikidata or Wikipedia entry.

`scripts/landmarks.py` runs 98 searches with known answers, and all pass. The list was used for tuning, so expect less on new ones. A typical landmark search took 0.9 ms and 95% took under 6.4 ms. Address accuracy did not change: 99.80% of 120,000 sampled searches.

### Described by what is near

`src/context.rs` splits a query at the first clear cue ("near", "opposite", "across the road from", "corner of", "between") into the thing and where it is. Where it is can be a landmark, an address, a road, an intersection, a block, or another query of the same kind, one level deep. A road is measured by its houses and not its middle. Two streets named without a suburb are matched everywhere in the country they come within about 65 m of each other, or 120 m when the corner is only a clue to something else. If the thing isn't found, the reference place comes back with `low` confidence and a note.

To test it, 7,286 searches were generated from real places and what is near them. The right place came first:

| Search | Before | Now |
|---|---|---|
| near a landmark | 65.5% | 95.9% |
| near a landmark, suburb given | 28.6% | 98.5% |
| on a road, suburb given | 89.4% | 97.5% |
| on a road | 56.5% | 95.0% |
| near a corner, suburb given | 58.6% | 92.0% |
| near a corner | 0.0% | 91.1% |

Some of the misses at corners are streets that don't meet, because the test pairs streets by distance. A typical search of this kind took 0.8 ms and 95% took under 4.9 ms.

### Street addresses and extra places

`scripts/enrich.py` ran once over Overture Maps and six government lists. [sources.md](sources.md) has their dates and licences. It gave 81,739 mapped places a street address and added 78,627 places. Another 99,341 addresses come from the map's own tags, which were ignored before.

To test each source, its addresses were compared with ones mappers had entered: Overture 91%, Victorian schools 92%, NSW schools 98%, aged care 93%, NSW liquor 87%, fire, police and ambulance 85%, petrol 91%. The nearest G-NAF address, which was the only answer before, agreed 71% of the time.

Adding these places changed none of 66,837 suburb, street and address searches.

## Changes over time

`geoau compare` joins two data files by id and writes the differences to `history.db`. Comparing Victoria, August to November 2026, took 5 seconds. Its counts of added (20,969) and retired (4,651) addresses match a separate SQL comparison of the source tables.

`past.db` holds the same for the releases before geoau existed. `scripts/past.py` fetches each past release, keeps only what differs from the one before, and `geoau past` loads it: 21 comparisons, 5.1 million changes, 1.2 GB with landmarks. It never changes afterwards, so the daily backups leave it out. The API reads both files as one.

- **The copies are sound.** For 532,339 current addresses the copy gives the position within 10 cm and the same accuracy and parcel in every case, and the same text in all but 25, which differ in postcode.
- **A past address is the current one with every later change undone.** Checked against the real releases of May 2021, February 2023 and February 2024: all 11,783 sampled addresses had the right text and parcel, and none of 707 later ones was listed.
- **Landmarks** are matched by OpenStreetMap id, or by name within 150 m when they have been drawn again. A shift counts as a move from 50 m plus half the size of the place.
- **Recheck** looks for a retired address by its text when G-NAF gives no link to the new id.

G-NAF's ADDRESS_FEATURE files link 234,684 ids into 115,993 addresses, going back to 2018. They are built into the data file, so a search for an old name or number answers with the current address.
