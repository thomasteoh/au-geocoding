package api

import (
	"context"
	"database/sql"
	"testing"

	_ "modernc.org/sqlite"

	"auplaces/internal/schema"
	"ausystem/shared/contract"
	"ausystem/shared/normalise"
)

// statesDB is a dataset with localities of one name in several states, where
// the busiest one is not always the one asked for.
func statesDB(t *testing.T) *sql.DB {
	t.Helper()
	db, err := sql.Open("sqlite", ":memory:")
	if err != nil {
		t.Fatal(err)
	}
	db.SetMaxOpenConns(1)
	t.Cleanup(func() { db.Close() })
	for _, s := range []string{schema.SchemaSQL, schema.AliasSchemaSQL,
		`INSERT INTO address (gnaf_pid, street_number, street_name, street_type, locality_name, state, postcode, latitude, longitude, confidence, geocode_rel) VALUES
			('V1', '1', 'SMITH', 'STREET', 'RICHMOND', 'VIC', '3121', -37.82, 145.00, 2, 6),
			('V2', '2', 'SMITH', 'STREET', 'RICHMOND', 'VIC', '3121', -37.82, 145.00, 2, 6),
			('V3', '3', 'CHURCH', 'STREET', 'RICHMOND', 'VIC', '3121', -37.82, 145.00, 2, 6),
			('N1', '1', 'SMITH', 'STREET', 'RICHMOND', 'NSW', '2753', -33.60, 150.75, 2, 6),
			('E1', '211', 'WELLINGTON', 'PARADE', 'EAST MELBOURNE', 'VIC', '3002', -37.81, 144.98, 2, 6),
			('W1', '5', 'HAY', 'STREET', 'JOLIMONT', 'WA', '6014', -31.94, 115.80, 2, 6),
			('S1', '1', 'MARTIN', 'PLACE', 'SYDNEY', 'NSW', '2000', -33.87, 151.21, 2, 6),
			('P1', '1', 'SYDNEY SMITH', 'DRIVE', 'PENRITH', 'NSW', '2750', -33.75, 150.70, 2, 6)`,
		`INSERT INTO addr_trgm (gnaf_pid, street_number, street_name, locality_name, state, postcode)
			SELECT gnaf_pid, street_number, street_name, locality_name, state, postcode FROM address`,
		`INSERT INTO alias_locality (alias, locality_name, state) VALUES ('JOLIMONT', 'EAST MELBOURNE', 'VIC')`,
	} {
		if _, err := db.Exec(s); err != nil {
			t.Fatal(err)
		}
	}
	return db
}

func TestStateDecidesBetweenNamesakes(t *testing.T) {
	db := statesDB(t)
	for _, c := range []struct {
		q, id string
		score float64 // 0: not checked
	}{
		{"Richmond", "locality:RICHMOND|VIC", 1}, // no state: the busiest
		{"Richmond VIC", "locality:RICHMOND|VIC", 1},
		{"Richmond NSW", "locality:RICHMOND|NSW", 1},
		{"Richmond 2753", "locality:RICHMOND|NSW", 1},
		{"Richmond 2999", "locality:RICHMOND|NSW", 1}, // only the postcode's range says NSW
		{"Richmond WA", "locality:RICHMOND|VIC", otherStateScore},
		{"Jolimont", "locality:JOLIMONT|WA", 1},
		{"Jolimont WA", "locality:JOLIMONT|WA", 1},
		{"Jolimont VIC", "locality:EAST MELBOURNE|VIC", 1},
		{"Jolimont 3002", "locality:EAST MELBOURNE|VIC", 1},
		{"1 Smith St Richmond NSW", "N1", 0},
		{"1 Smith St Richmond 2999", "N1", 0},
		{"1 Smith St Richmond VIC", "V1", 0},
		{"211 Wellington Pde Jolimont VIC", "E1", 0},
		{"PO Box 7 Richmond NSW", "locality:RICHMOND|NSW", 1},
		{"1 Smith St Sydney NSW 2000", "(none)", 0}, // not SYDNEY SMITH DRIVE, PENRITH
	} {
		n := normalise.Normalise(c.q)
		resp, err := Resolve(context.Background(), db, contract.ResolveRequest{Kind: contract.KindAddress,
			Generate: n.Generate, Score: n.Tokens, State: n.State, Postcode: n.Postcode, Limit: 5})
		got, score := "(none)", 0.0
		if err == nil && len(resp.Candidates) > 0 {
			got, score = resp.Candidates[0].ID.PID, resp.Candidates[0].MatchScore
		}
		if got != c.id || c.score != 0 && score != c.score {
			t.Errorf("%-34q got %s (%.2f), want %s (%.2f)", c.q, got, score, c.id, c.score)
		}
	}
	// A street centre comes from the asked-for state too.
	n := normalise.Normalise("Smith St Richmond NSW")
	resp, err := Resolve(context.Background(), db, contract.ResolveRequest{Kind: contract.KindAddress,
		Generate: n.Generate, Score: n.Tokens, State: n.State, Limit: 5})
	if err != nil || len(resp.Candidates) != 2 || resp.Candidates[0].Text != "SMITH STREET, RICHMOND NSW 2753" ||
		resp.Candidates[1].MatchScore >= resp.Candidates[0].MatchScore {
		t.Errorf("Smith St Richmond NSW: %+v, %v", resp.Candidates, err)
	}
}
