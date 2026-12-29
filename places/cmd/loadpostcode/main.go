// loadpostcode loads ABS Postal Areas (POA, ASGS Edition 3, 2021) into the
// serving DB's postcode tables (schema.PostcodeSchemaSQL): each area's rings
// for "which postcode is this point in", and a representative point inside it
// for postcode-level answers. It reads the .shp/.dbf pair with the boundary
// reader cmd/loadboundary uses.
//
// The default keeps every postcode, each in the state most of its addresses are
// in (an area with no addresses takes its postcode range's state). A one-state
// build keeps only its own with -prefix and -state (Victoria: -prefix 3 -state
// VIC; its 8xxx postcodes are PO boxes and have no postal area). The ABS publishes
// GDA2020 coordinates; G-NAF's are GDA94, about 1.8 m apart, which is far
// below what a postcode answer needs.
//
// The load is one transaction: the previous postcode tables survive any
// failure.
//
//	go run ./cmd/loadpostcode -db data/vic.db \
//	  -shp POA_2021_AUST_GDA2020.shp -dbf POA_2021_AUST_GDA2020.dbf
package main

import (
	"database/sql"
	"errors"
	"flag"
	"fmt"
	"log"
	"strconv"
	"strings"

	_ "modernc.org/sqlite"

	"auplaces/internal/boundary"
	"auplaces/internal/match"
	"auplaces/internal/schema"
)

func main() {
	dbPath := flag.String("db", "data/vic.db", "SQLite DB path; refused while a server has it open")
	shpPath := flag.String("shp", "data/POA_2021_AUST_GDA2020.shp", "ABS POA shapefile")
	dbfPath := flag.String("dbf", "data/POA_2021_AUST_GDA2020.dbf", "ABS POA attributes")
	prefix := flag.String("prefix", "", "comma-separated postcode prefixes to keep (default: all)")
	state := flag.String("state", "", "state the kept postcodes belong to (default: from the dataset's addresses)")
	flag.Parse()

	r, err := boundary.Open(*shpPath, *dbfPath)
	if err != nil {
		log.Fatalf("open shapefile: %v", err)
	}
	recs, err := r.ReadAll()
	r.Close()
	if err != nil {
		log.Fatalf("read shapefile: %v", err)
	}
	areas := selectAreas(recs, strings.Split(*prefix, ","))
	fmt.Printf("shapefile records: %d, kept: %d\n", len(recs), len(areas))

	db, release, err := schema.OpenWriter(*dbPath)
	if err != nil {
		log.Fatalf("open: %v", err)
	}
	stateOf := func(string) (string, error) { return *state, nil }
	if *state == "" {
		stateOf = func(pc string) (string, error) { return addressState(db, pc) }
	}
	st, err := load(db, areas, stateOf)
	db.Close()
	release()
	if err != nil {
		log.Fatalf("load postcodes (DB unchanged): %v", err)
	}
	fmt.Printf("postcodes: %d (%d rings, %d holes; representative point: %d centroid, %d pole)\n",
		st.postcodes, st.outers, st.holes, st.centroid, st.pole)
}

// area is one postal area to load.
type area struct {
	postcode string
	areaKm2  float64
	parts    [][]boundary.Point
}

// addressState is the state most of a postcode's addresses are in, or the one
// its number range belongs to when it has none.
func addressState(db *sql.DB, postcode string) (string, error) {
	var st string
	err := db.QueryRow(`SELECT state FROM address WHERE postcode = ?
		GROUP BY state ORDER BY COUNT(*) DESC LIMIT 1`, postcode).Scan(&st)
	if errors.Is(err, sql.ErrNoRows) {
		return match.PostcodeState(postcode), nil
	}
	return st, err
}

// selectAreas keeps the records whose POA_CODE21 starts with a prefix and
// that have geometry. An empty prefix keeps them all; the ABS's non-numeric
// codes (ZZZZ, "outside Australia") are never postcodes.
func selectAreas(recs []boundary.Locality, prefixes []string) []area {
	var out []area
	for _, rec := range recs {
		code := strings.TrimSpace(rec.Attrs["POA_CODE21"])
		if _, err := strconv.Atoi(code); err != nil || len(code) != 4 || len(rec.Polygon.Parts) == 0 {
			continue
		}
		keep := false
		for _, p := range prefixes {
			if p = strings.TrimSpace(p); strings.HasPrefix(code, p) {
				keep = true
			}
		}
		if !keep {
			continue
		}
		km2, _ := strconv.ParseFloat(strings.TrimSpace(rec.Attrs["AREASQKM21"]), 64)
		out = append(out, area{postcode: code, areaKm2: km2, parts: rec.Polygon.Parts})
	}
	return out
}

type loadStats struct{ postcodes, outers, holes, centroid, pole int }

// load replaces the postcode tables in one transaction.
func load(db *sql.DB, areas []area, stateOf func(postcode string) (string, error)) (loadStats, error) {
	var st loadStats
	states := make([]string, len(areas))
	for i, a := range areas {
		s, err := stateOf(a.postcode)
		if err != nil {
			return st, fmt.Errorf("state of %s: %w", a.postcode, err)
		}
		states[i] = s
	}
	tx, err := db.Begin()
	if err != nil {
		return st, err
	}
	defer tx.Rollback()
	for _, s := range []string{schema.DropPostcodeSchemaSQL, schema.PostcodeSchemaSQL} {
		if _, err := tx.Exec(s); err != nil {
			return st, err
		}
	}
	pcStmt, err := tx.Prepare(`INSERT INTO postcode (postcode, state, rep_lat, rep_lon, area_km2, source) VALUES (?, ?, ?, ?, ?, 'ABS POA 2021')`)
	if err != nil {
		return st, err
	}
	defer pcStmt.Close()
	outerStmt, err := tx.Prepare(`INSERT INTO postcode_shape (rowid, _shape, postcode) VALUES (?, geopoly_ccw(?), ?)`)
	if err != nil {
		return st, err
	}
	defer outerStmt.Close()
	holeStmt, err := tx.Prepare(`INSERT INTO postcode_shape_hole (_shape, outer_id, postcode) VALUES (geopoly_ccw(?), ?, ?)`)
	if err != nil {
		return st, err
	}
	defer holeStmt.Close()

	var nextID int64
	for i, a := range areas {
		outers, holes, orphans := boundary.ClassifyRings(a.parts)
		if len(orphans) > 0 {
			log.Printf("postcode %s: %d holes outside every outer ring, dropped", a.postcode, len(orphans))
		}
		if len(outers) == 0 {
			log.Printf("postcode %s: no usable ring, skipped", a.postcode)
			continue
		}
		ids := make([]int64, len(outers))
		for r, ring := range outers {
			gj, err := boundary.ToGeoJSON(ring)
			if err != nil {
				ids[r] = -1
				continue
			}
			nextID++
			ids[r] = nextID
			if _, err := outerStmt.Exec(nextID, gj, a.postcode); err != nil {
				return st, fmt.Errorf("insert %s: %w", a.postcode, err)
			}
			st.outers++
		}
		for _, h := range holes {
			gj, err := boundary.ToGeoJSON(h.Ring)
			if err != nil || ids[h.Outer] < 0 {
				continue
			}
			if _, err := holeStmt.Exec(gj, ids[h.Outer], a.postcode); err != nil {
				return st, fmt.Errorf("insert hole %s: %w", a.postcode, err)
			}
			st.holes++
		}
		p, method := boundary.InteriorPoint(outers, holes, 1e-4)
		if method == "centroid" {
			st.centroid++
		} else {
			st.pole++
		}
		if _, err := pcStmt.Exec(a.postcode, states[i], p.Y, p.X, a.areaKm2); err != nil {
			return st, fmt.Errorf("insert postcode %s: %w", a.postcode, err)
		}
		st.postcodes++
	}
	return st, tx.Commit()
}
