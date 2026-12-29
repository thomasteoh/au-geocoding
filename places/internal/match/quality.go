package match

// Which parts of a query a row agrees with, and lookups for a query that names
// a street but no known suburb.

import (
	"context"
	"database/sql"
	"strconv"
	"strings"

	"ausystem/shared/contract"
)

// Detail compares row with every part of an address the query names. state is
// the state the caller asked for, "" for none.
func Detail(q Query, row Candidate, state string) *contract.MatchDetail {
	exact := func(want, have string) string {
		switch {
		case want == "":
			return ""
		case want == have:
			return contract.MatchExact
		}
		return contract.MatchNone
	}
	near := func(want, have string) string {
		if want != "" && want != have && levenshteinSim(want, have) >= nearStreetInLocality {
			return contract.MatchNear
		}
		return exact(want, have)
	}
	number, have := q.Field("street_number"), row.StreetNumber
	if number == "" {
		number, have = q.Field("lot_number"), row.LotNumber
	}
	d := &contract.MatchDetail{
		Unit:       exact(q.Field("flat_number"), row.FlatNumber),
		Level:      exact(q.Field("level_number"), row.LevelNumber),
		Number:     exact(number, have),
		Street:     near(q.streetText(), row.StreetName),
		StreetType: exact(q.Field("street_type"), row.StreetType),
		Locality:   near(q.Field("locality_name"), row.Locality),
		State:      exact(state, row.State),
		Postcode:   exact(q.Field("postcode"), row.Postcode),
	}
	// Words the parser could not split may hold more than the street name.
	if d.Street == contract.MatchNone && q.streetWords() > 1 {
		for i, f := range q.Fields {
			if f == "street_name" && q.Score[i] == row.StreetName {
				d.Street = contract.MatchNear
			}
		}
	}
	if row.NumberLast != "" && d.Number != contract.MatchExact && inRange(number, row) {
		d.Number = contract.MatchRange
	}
	return d
}

func inRange(number string, row Candidate) bool {
	n, err := strconv.Atoi(number)
	lo, err1 := strconv.Atoi(row.StreetNumber)
	hi, err2 := strconv.Atoi(row.NumberLast)
	return err == nil && err1 == nil && err2 == nil && n >= lo && n <= hi
}

func (q Query) streetWords() int {
	n := 0
	for _, f := range q.Fields {
		if f == "street_name" {
			n++
		}
	}
	return n
}

func (q Query) streetText() string {
	var w []string
	for i, f := range q.Fields {
		if f == "street_name" && i < len(q.Score) {
			w = append(w, q.Score[i])
		}
	}
	return strings.Join(w, " ")
}

// BroadStreet returns the street name to look up when a query names a street
// and number but no suburb the dataset knows, so that generation would read
// every address on every street of that name. A misspelt name is corrected to
// the nearest one. It returns "" for any other query.
func (fs *FuzzySet) BroadStreet(q Query) string {
	if q.Field("street_number") == "" || q.streetWords() != 1 {
		return ""
	}
	if loc := q.Field("locality_name"); loc != "" {
		if _, sim := fs.NearestLocality(loc); sim >= nearStreetInLocality {
			return ""
		}
	}
	name := q.Field("street_name")
	if fs.streets[name] {
		return name
	}
	best, bestSim := "", 0.0
	for st := range fs.streets {
		s := levenshteinSim(name, st)
		if s < nearStreetInLocality || s < bestSim {
			continue
		}
		// Ties go to the name found in most suburbs, then alphabetically, so
		// the answer does not depend on map order.
		if s == bestSim && best != "" {
			if a, b := len(fs.streetLocs[st]), len(fs.streetLocs[best]); a < b || a == b && st > best {
				continue
			}
		}
		best, bestSim = st, s
	}
	return best
}

// GenerateBroad finds addresses at the query's number on any street called
// street: first in the postcode or state asked for, then anywhere. Within each,
// a street that covers the number in a range counts, and a street with no such
// number is returned as a row with no PID and no number.
func GenerateBroad(ctx context.Context, db *sql.DB, q Query, street, state string, cap int) ([]Candidate, error) {
	type scope struct {
		where string
		arg   string
	}
	var scopes []scope
	if pc := q.Field("postcode"); pc != "" {
		scopes = append(scopes, scope{` AND a.postcode = ?`, pc})
	}
	if state != "" {
		scopes = append(scopes, scope{` AND a.state = ?`, state})
	}
	scopes = append(scopes, scope{})
	for _, sc := range scopes {
		for _, find := range []func(context.Context, *sql.DB, Query, string, string, []any, int) ([]Candidate, error){
			numbered, ranged, streetsNamed,
		} {
			var args []any
			if sc.arg != "" {
				args = append(args, sc.arg)
			}
			out, err := find(ctx, db, q, street, sc.where, args, cap)
			if err != nil || len(out) > 0 {
				return out, err
			}
		}
	}
	return nil, nil
}

// InRange returns the addresses on street in locality whose number range
// covers the query's number ("12" for 10-14), best first.
func InRange(ctx context.Context, db *sql.DB, q Query, street, locality, state string, cap int) ([]Candidate, error) {
	return ranged(ctx, db, q, street, ` AND r.locality_name = ? AND a.state = ?`, []any{locality, state}, cap)
}

const candidateColumns = `a.gnaf_pid, a.flat_number, a.lot_number, a.level_number, a.street_number,
	a.street_name, a.street_type, a.locality_name, a.state, a.postcode, a.latitude, a.longitude,
	a.confidence, a.geocode_rel`

func numbered(ctx context.Context, db *sql.DB, q Query, street, where string, args []any, cap int) ([]Candidate, error) {
	number := q.Field("street_number")
	n, err := strconv.Atoi(number)
	if err != nil || !hasUnitColumns(ctx, db) {
		return nil, nil
	}
	// buildaddr stores the number as an integer, the test schema as text.
	args = append([]any{street, n, number}, args...)
	args = append(args, q.Field("street_type"), q.Field("flat_number"), cap)
	return queryCandidates(ctx, db, `SELECT `+candidateColumns+`, ''
		FROM address a WHERE a.street_name = ? AND a.street_number IN (?, ?)`+where+`
		ORDER BY COALESCE(a.street_type, '') = ? DESC, a.flat_number = ? DESC, a.primary_sec <> 'S' DESC, a.rowid
		LIMIT ?`, args...)
}

func ranged(ctx context.Context, db *sql.DB, q Query, street, where string, args []any, cap int) ([]Candidate, error) {
	n, err := strconv.Atoi(q.Field("street_number"))
	if err != nil || !hasUnitColumns(ctx, db) || !hasTable(ctx, db, "addr_range") {
		return nil, nil
	}
	args = append([]any{street, n, n}, args...)
	args = append(args, n, q.Field("street_type"), q.Field("flat_number"), cap)
	// Odd and even numbers are usually on opposite sides, so 11 is less likely
	// to be part of 10-14 than of 9-13.
	return queryCandidates(ctx, db, `SELECT `+candidateColumns+`, r.number_last
		FROM addr_range r JOIN address a ON a.gnaf_pid = r.gnaf_pid
		WHERE r.street_name = ? AND r.number_first <= ? AND r.number_last >= ?`+where+`
		ORDER BY (? - r.number_first) % 2 = 0 DESC, COALESCE(a.street_type, '') = ? DESC, a.flat_number = ? DESC,
			a.primary_sec <> 'S' DESC, r.number_last - r.number_first, a.rowid
		LIMIT ?`, args...)
}

func streetsNamed(ctx context.Context, db *sql.DB, q Query, street, where string, args []any, cap int) ([]Candidate, error) {
	args = append([]any{street}, args...)
	args = append(args, q.Field("street_type"), cap)
	return queryCandidates(ctx, db, `SELECT '', '', '', '', '', a.street_name, a.street_type, a.locality_name, a.state,
			MIN(a.postcode), AVG(a.latitude), AVG(a.longitude), 0, 0, ''
		FROM address a WHERE a.street_name = ?`+where+`
		GROUP BY a.street_name, a.street_type, a.locality_name, a.state
		ORDER BY COALESCE(a.street_type, '') = ? DESC, COUNT(*) DESC, a.state, a.locality_name
		LIMIT ?`, args...)
}

func queryCandidates(ctx context.Context, db *sql.DB, query string, args ...any) ([]Candidate, error) {
	rows, err := db.QueryContext(ctx, query, args...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []Candidate
	for rows.Next() {
		var c Candidate
		var typ, pc sql.NullString
		if err := rows.Scan(&c.PID, &c.FlatNumber, &c.LotNumber, &c.LevelNumber, &c.StreetNumber, &c.StreetName, &typ,
			&c.Locality, &c.State, &pc, &c.Lat, &c.Lon, &c.Confidence, &c.GeocodeRel, &c.NumberLast); err != nil {
			return nil, err
		}
		c.StreetType, c.Postcode = typ.String, pc.String
		out = append(out, c)
	}
	return out, rows.Err()
}

func hasTable(ctx context.Context, db *sql.DB, name string) bool {
	var n int
	err := db.QueryRowContext(ctx, `SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?`, name).Scan(&n)
	return err == nil && n == 1
}
