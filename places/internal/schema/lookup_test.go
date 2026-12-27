package schema

import (
	"database/sql"
	"path/filepath"
	"testing"

	_ "modernc.org/sqlite"
)

func TestBuildLookups(t *testing.T) {
	db, err := sql.Open("sqlite", filepath.Join(t.TempDir(), "t.db"))
	if err != nil {
		t.Fatal(err)
	}
	defer db.Close()
	for _, s := range []string{SchemaSQL,
		`CREATE TABLE ADDRESS_DETAIL (address_detail_pid, street_locality_pid, number_last, postcode)`,
		`CREATE TABLE STREET_LOCALITY (street_locality_pid, locality_pid, street_name, street_type_code, date_retired)`,
		`CREATE TABLE LOCALITY (locality_pid, locality_name, state_pid, date_retired)`,
		`CREATE TABLE STATE (state_pid, state_abbreviation)`,
		`INSERT INTO STATE VALUES (2, 'VIC')`,
		`INSERT INTO LOCALITY VALUES ('L1', 'Quiet', 2, ''), ('L2', 'Busy', 2, NULL), ('L3', 'Gone', 2, '2020-01-01')`,
		`INSERT INTO STREET_LOCALITY VALUES ('S1', 'L1', 'High', 'STREET', ''), ('S2', 'L2', 'High', 'STREET', NULL), ('S3', 'L3', 'High', 'STREET', '')`,
		`INSERT INTO ADDRESS_DETAIL VALUES ('A1', 'S1', '14', '3001'), ('A2', 'S2', '', '3002'), ('A3', 'S2', NULL, '3002'), ('A4', 'S2', '8', '3003')`,
		`INSERT INTO address (gnaf_pid, street_number, street_name, locality_name, state, latitude, longitude, confidence, geocode_rel) VALUES
			('A1', 10, 'HIGH', 'QUIET', 'VIC', 0, 0, 2, 6), ('A4', 8, 'HIGH', 'BUSY', 'VIC', 0, 0, 2, 6)`,
	} {
		if _, err := db.Exec(s); err != nil {
			t.Fatal(err)
		}
	}
	for range 2 { // safe to run again
		if err := BuildLookups(db); err != nil {
			t.Fatal(err)
		}
	}
	var got string
	if err := db.QueryRow(`SELECT group_concat(locality_name || ' ' || postcode, ', ') FROM (SELECT * FROM suggest_idx WHERE suggest_idx MATCH '"HI"*')`).Scan(&got); err != nil || got != "BUSY 3002, QUIET 3001" {
		t.Errorf("suggestions %q (%v), want the busiest first with its commonest postcode", got, err)
	}
	if err := db.QueryRow(`SELECT group_concat(gnaf_pid || ':' || number_first || '-' || number_last) FROM addr_range`).Scan(&got); err != nil || got != "A1:10-14" {
		t.Errorf("ranges %q (%v), want only A1", got, err)
	}
}
