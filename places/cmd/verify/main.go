// verify runs the P1 stage-5 integrity gate on a built dataset. It is the
// mandatory pre-publish check: R1.4 makes an interrupted bulk load yield a
// corrupt file (journal_mode=OFF, synchronous=OFF), so a structurally valid
// DB is not enough — the gate must be run and pass before anything is swapped
// in. All four checks must pass:
//
//  1. PRAGMA integrity_check = ok
//  2. FTS5 integrity-check (each trigram table)
//  3. Row counts within tolerance of source published counts
//  4. Checksum recorded for the published artifact
//
// Plus a smoke query set: known addresses go through the resolver and reverse
// geocoding and come back as the right street address.
package main

import (
	"context"
	"crypto/sha256"
	"database/sql"
	"encoding/hex"
	"encoding/json"
	"flag"
	"fmt"
	"io"
	"log"
	"os"

	_ "modernc.org/sqlite"

	"auplaces/internal/api"
	"auplaces/internal/match"
)

func main() {
	dbPath := flag.String("db", "data/vic.db", "dataset to verify")
	outPath := flag.String("out", "", "verify report output (default: <db>.verify.json)")
	partial := flag.Bool("partial", false, "pass a dataset whose POIs or boundaries are not loaded yet (a build in progress, not one to serve)")
	flag.Parse()

	if *outPath == "" {
		*outPath = *dbPath + ".verify.json"
	}

	db, err := sql.Open("sqlite", *dbPath)
	if err != nil {
		log.Fatalf("open: %v", err)
	}
	defer db.Close()

	report := verifyReport{DB: *dbPath, OK: true, Checks: []checkResult{}}

	// 1. PRAGMA integrity_check.
	if err := db.QueryRow(`PRAGMA integrity_check`).Scan(&report.Integrity); err != nil {
		log.Fatalf("integrity_check: %v", err)
	}
	report.add("integrity_check", report.Integrity == "ok", report.Integrity)
	if report.Integrity != "ok" {
		report.OK = false
	}

	// 2. FTS5 integrity-check over each trigram table. The FTS5 integrity-check
	// is invoked as INSERT INTO tbl(tbl) VALUES('integrity-check'), where tbl
	// is the table name used as a column.
	for _, tbl := range []string{"addr_trgm", "poi_trgm", "suggest_idx"} {
		// Check the table exists first.
		var exists string
		if err := db.QueryRow(`SELECT name FROM sqlite_master WHERE type='table' AND name=?`, tbl).Scan(&exists); err != nil {
			// POIs and the lookup tables come from separate tools, so a build
			// in progress may lack them; a dataset to serve must not.
			ok := *partial && tbl != "addr_trgm"
			report.add("fts5_integrity_"+tbl, ok, fmt.Sprintf("absent (not loaded): %v", err))
			if !ok {
				report.OK = false
			}
			continue
		}
		// Invoke the integrity check. The FTS5 integrity-check validates the
		// index and raises an error if corrupt; a clean run means the index is
		// consistent. We run it as an Exec and treat success as pass.
		if _, err := db.Exec(`INSERT INTO ` + tbl + `(` + tbl + `) VALUES('integrity-check')`); err != nil {
			report.add("fts5_integrity_"+tbl, false, fmt.Sprintf("check error: %v", err))
			report.OK = false
			continue
		}
		report.add("fts5_integrity_"+tbl, true, "ok")
	}

	// 3. Row counts within tolerance of source published counts.
	// Expected counts are state-aware (R1.2): a VIC-only build wants the VIC
	// count; a full-AU build wants the national count. Derive the address want
	// from the loaded STATE rows — the G-NAF address count scales with which
	// states are present. POIs and boundaries come from separate loaders; their
	// counts are known for Victoria and for the whole country (see layerWant).
	states, err := loadedStates(db)
	if err != nil {
		log.Fatalf("derive states: %v", err)
	}
	addressWant := int64(0)
	for _, st := range states {
		addressWant += stateAddressWant[st]
	}
	// Fall back to the VIC count if no state could be derived (e.g. a legacy
	// dataset that predates the STATE table carrying abbreviations).
	if addressWant == 0 {
		addressWant = 4184145
	}
	counts := map[string]int64{"address": addressWant}
	for tbl, n := range layerWant(states) {
		counts[tbl] = n
	}
	for tbl, want := range counts {
		var n int64
		if err := db.QueryRow(`SELECT count(*) FROM ` + tbl).Scan(&n); err != nil {
			ok := *partial && tbl != "address"
			report.add("rowcount_"+tbl, ok, fmt.Sprintf("table absent: %v", err))
			if !ok {
				report.OK = false
			}
			continue
		}
		if want == 0 { // no known count for this set of states
			report.add("rowcount_"+tbl, n > 0, fmt.Sprintf("rows=%d (no expected count for %v)", n, states))
			if n == 0 {
				report.OK = false
			}
			continue
		}
		// Tolerance ±5% (the build may filter/merge; exact match is not required).
		lo, hi := int64(float64(want)*0.95), int64(float64(want)*1.05)
		ok := n >= lo && n <= hi
		report.add(fmt.Sprintf("rowcount_%s", tbl), ok, fmt.Sprintf("rows=%d want=%d (tol ±5%%)", n, want))
		if !ok {
			report.OK = false
		}
	}
	// The lookup tables buildsuggest makes. Without them the server still
	// answers, only wrongly: no suggestions, no number ranges.
	for _, tbl := range []string{"suggest_idx", "addr_range"} {
		var n int64
		err := db.QueryRow(`SELECT count(*) FROM ` + tbl).Scan(&n)
		ok := err == nil && n > 0 || *partial
		report.add("lookup_"+tbl, ok, fmt.Sprintf("rows=%d err=%v (built by buildsuggest)", n, err))
		if !ok {
			report.OK = false
		}
	}
	// Optional tables (aliases from buildaddr, postal areas from
	// loadpostcode): the server answers without them (buildaddr leaves the
	// alias tables empty when G-NAF's were not loaded), so their row counts
	// are recorded but do not decide the gate.
	for _, tbl := range []string{"alias_locality", "alias_street", "postcode"} {
		var n int64
		if err := db.QueryRow(`SELECT count(*) FROM ` + tbl).Scan(&n); err != nil {
			report.add("optional_"+tbl, true, "absent (not loaded)")
			continue
		}
		report.add("optional_"+tbl, true, fmt.Sprintf("rows=%d", n))
	}

	// 4. Checksum of the published artifact.
	sum, err := sha256File(*dbPath)
	if err != nil {
		log.Fatalf("checksum: %v", err)
	}
	report.SHA256 = sum
	report.add("checksum_sha256", sum != "", sum)

	// Smoke query set: known addresses, typed as people type them, go through
	// the real resolver (the /search ladder) and must land on the right
	// street address; each then goes back through reverse geocoding, which
	// must find it from its own point. A direct SQL lookup proved only that
	// the table was queryable, not that matching or addr_rt work. Expected
	// values are street addresses, not PIDs: G-NAF has one PID per unit.
	for _, s := range smokeSet {
		got, err := smokeResolve(db, s.query, s.want)
		ok := err == nil
		report.add("smoke_"+s.query, ok, fmt.Sprintf("got=%s want=%s err=%v", got, s.want, err))
		if !ok {
			report.OK = false
		}
	}

	// Write the report.
	b, err := jsonMarshal(report)
	if err != nil {
		log.Fatalf("marshal: %v", err)
	}
	if err := os.WriteFile(*outPath, b, 0644); err != nil {
		log.Fatalf("write report: %v", err)
	}
	fmt.Printf("verify report written to %s\n", *outPath)
	if report.OK {
		fmt.Println("VERIFY OK — dataset passed the integrity gate")
	} else {
		fmt.Println("VERIFY FAILED — dataset must not be published")
		os.Exit(1)
	}
}

type verifyReport struct {
	DB        string        `json:"db"`
	OK        bool          `json:"ok"`
	Integrity string        `json:"integrity_check"`
	SHA256    string        `json:"sha256"`
	Checks    []checkResult `json:"checks"`
}

type checkResult struct {
	Name   string `json:"name"`
	Pass   bool   `json:"pass"`
	Detail string `json:"detail,omitempty"`
}

func (r *verifyReport) add(name string, pass bool, detail string) {
	r.Checks = append(r.Checks, checkResult{Name: name, Pass: pass, Detail: detail})
}

// layerWant is the expected POI and boundary counts for a dataset covering
// states: Victoria's (POIs as cleaned of out-of-region rows on 2026-12-09), the
// country's (November 2026 build), or 0 for another subset, where any rows do.
func layerWant(states []string) map[string]int64 {
	switch {
	case len(states) == 0, len(states) == 1 && states[0] == "VIC":
		return map[string]int64{"poi": 62594, "boundary": 2979}
	case len(states) == len(stateAddressWant):
		return map[string]int64{"poi": 222016, "boundary": 15787}
	}
	return map[string]int64{"poi": 0, "boundary": 0}
}

// loadedStates returns the G-NAF state abbreviations present in the STATE
// table, sorted. An empty result (legacy dataset, no STATE abbreviations)
// falls back to the VIC-only want in the caller.
func loadedStates(db *sql.DB) ([]string, error) {
	rows, err := db.Query(`SELECT state_abbreviation FROM STATE ORDER BY state_abbreviation`)
	if err != nil {
		// The STATE table is always created by loadreal; its absence means the
		// dataset predates state-aware builds. Report empty so the caller can
		// fall back to the VIC count.
		return nil, nil
	}
	defer rows.Close()
	var states []string
	for rows.Next() {
		var st string
		if err := rows.Scan(&st); err != nil {
			return nil, err
		}
		states = append(states, st)
	}
	if err := rows.Err(); err != nil {
		return nil, err
	}
	return states, nil
}

// stateAddressWant is the served G-NAF address count per state, used as the
// ±5% tolerance want for rowcount_address. These are the served counts after
// the locality/retired filter (measured from the Nov 2026 build), not the raw
// published G-NAF counts. A state absent from the table contributes 0; the
// caller sums only present states so a VIC-only or full-AU build gets the
// right want.
var stateAddressWant = map[string]int64{
	"ACT": 252143,
	"NSW": 4951388,
	"NT":  114069,
	"OT":  3857,
	"QLD": 3328715,
	"SA":  1167379,
	"TAS": 356277,
	"VIC": 4201193,
	"WA":  1602598,
}

// smokeSet is the verify smoke: queries from testdata/golden.tsv whose
// expected answer is number|street_name|street_type|locality.
var smokeSet = []struct{ query, want string }{
	{"36 Collins St Melbourne VIC 3000", "36|COLLINS|STREET|MELBOURNE"},
	{"634 Bridge Rd Richmond VIC 3121", "634|BRIDGE|ROAD|RICHMOND"},
	{"223 Malop St Geelong", "223|MALOP|STREET|GEELONG"},
}

// smokeResolve resolves query through api.Search, checks the top candidate is
// the expected street address, and checks match.Reverse finds that address
// from its own coordinates. It returns what it found, for the report.
func smokeResolve(db *sql.DB, query, want string) (string, error) {
	ctx := context.Background()
	resp := api.Search(ctx, db, api.SearchRequest{Query: query, Limit: 1})
	if len(resp.Candidates) == 0 || resp.Candidates[0].Kind != "address" {
		return "", fmt.Errorf("no address candidate (strategy %q)", resp.Strategy)
	}
	top := resp.Candidates[0]
	var got string
	if err := db.QueryRowContext(ctx, `
		SELECT coalesce(street_number, '') || '|' || street_name || '|' || coalesce(street_type, '') || '|' || locality_name
		FROM address WHERE gnaf_pid = ?`, top.ID).Scan(&got); err != nil {
		return top.ID, fmt.Errorf("candidate %s: %w", top.ID, err)
	}
	if got != want {
		return got, fmt.Errorf("resolved to the wrong address")
	}
	// The nearest address to the candidate's own point is at distance zero
	// (it, or a unit sharing its geocode) if addr_rt is consistent with address.
	near, err := match.ReverseWithin(ctx, db, top.Lon, top.Lat, 1, 50)
	if err != nil {
		return got, fmt.Errorf("reverse: %w", err)
	}
	if len(near) == 0 || near[0].DistanceM > 1 {
		return got, fmt.Errorf("reverse from %s's own point found nothing there", top.ID)
	}
	return got, nil
}

// sha256File computes the SHA-256 of a file.
func sha256File(path string) (string, error) {
	f, err := os.Open(path)
	if err != nil {
		return "", err
	}
	defer f.Close()
	h := sha256.New()
	if _, err := io.Copy(h, f); err != nil {
		return "", err
	}
	return hex.EncodeToString(h.Sum(nil)), nil
}

// jsonMarshal pretty-prints the report.
func jsonMarshal(v any) ([]byte, error) {
	b, err := json.MarshalIndent(v, "", "  ")
	if err != nil {
		return nil, err
	}
	return append(b, '\n'), nil
}
