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

| | Older system | geoau |
|---|---|---|
| Data on disk | 13.1 GB | 1.1 GB |
| Current addresses | 15.98 million | 15.98 million |
| Retired addresses, marked as retired | none | 1.06 million |
| Searches a second | about 25 | about 22,000 over HTTP |
| Search time, p50 and p99 | 101 and 1,176 ms | 0.6 and 1.4 ms |
| Right within 50 m, same 1,012 queries | 94.6% | 98.6% |

The older system leaves out the 1.06 million addresses G-NAF has retired. geoau finds them and marks them as retired.

`geoau check --sample 10000` ran 120,000 searches in 12 styles, including misspellings, missing parts and wrong postcodes. The first answer was right for 99.83%. One answer was marked `exact` or `high` and was wrong, where the misspelling made another real street name.

The reference set scored 143 of 148. In the other five, the expected answer was written for the older data, which lacked some lots and street suffixes.

## What these numbers don't show

Sampled queries start from G-NAF, so they have no addresses that G-NAF lacks and only the mistakes we thought to make. Real queries will be harder. The difficult search log is there to find out how much.

A set of 500 reference addresses had their street types removed and other damage done. 444 came back right first time and 10 more were in the list. Most of the rest name no street at all, such as "133 Warragul VIC".

## Known gaps

- PO box postcodes outside Victoria are missing, and only five in Victoria are present.
- There are no businesses or landmarks.
- Suburb answers have a point and a box, and no boundary.
- Census areas and council areas are not returned. Both need more source data.
- `geoau build` reads the SQLite copy made by the older system's loader. It should read the G-NAF download directly.
