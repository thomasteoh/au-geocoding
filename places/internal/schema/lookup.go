package schema

// Lookup tables the server needs beside address and its trigram index. They
// are derived from tables already in the dataset, so cmd/buildsuggest can add
// them to an existing one without a full rebuild.

import (
	"database/sql"
	"fmt"
)

// NumberIndexSQL answers "12 Main St" with no suburb: the trigram index would
// read and sort every address on every Main St first.
const NumberIndexSQL = `CREATE INDEX IF NOT EXISTS idx_addr_number ON address(street_name, street_number)`

// RangeTableSQL holds addresses that cover several street numbers. address
// carries only the first number of "10-14 Smith St", so 12 is found here.
const RangeTableSQL = `CREATE TABLE IF NOT EXISTS addr_range (
	street_name   TEXT NOT NULL,
	locality_name TEXT NOT NULL,
	number_first  INTEGER NOT NULL,
	number_last   INTEGER NOT NULL,
	gnaf_pid      TEXT NOT NULL,
	PRIMARY KEY (street_name, locality_name, number_first, gnaf_pid)
) WITHOUT ROWID`

// SuggestTableSQL is the autocomplete index, one row per street in a locality.
const SuggestTableSQL = `CREATE VIRTUAL TABLE suggest_idx USING fts5(
	street_locality_pid UNINDEXED,
	locality_pid UNINDEXED,
	street_name,
	street_type,
	locality_name,
	postcode,
	state,
	tokenize='ascii',
	prefix='2 3 4'
)`

// BuildLookups rebuilds idx_addr_number, addr_range and suggest_idx from
// address and the G-NAF tables, in one transaction.
func BuildLookups(db *sql.DB) error {
	tx, err := db.Begin()
	if err != nil {
		return err
	}
	defer tx.Rollback()
	for _, s := range []struct{ name, sql string }{
		{"number index", NumberIndexSQL},
		{"drop addr_range", `DROP TABLE IF EXISTS addr_range`},
		{"create addr_range", RangeTableSQL},
		{"fill addr_range", `
			INSERT INTO addr_range
			SELECT a.street_name, a.locality_name, CAST(a.street_number AS INTEGER),
			       CAST(ad.number_last AS INTEGER), a.gnaf_pid
			FROM ADDRESS_DETAIL ad JOIN address a ON a.gnaf_pid = ad.address_detail_pid
			WHERE ad.number_last IS NOT NULL AND ad.number_last <> ''
			  AND a.street_number <> ''
			  AND CAST(ad.number_last AS INTEGER) > CAST(a.street_number AS INTEGER)`},
		{"drop suggest_idx", `DROP TABLE IF EXISTS suggest_idx`},
		{"create suggest_idx", SuggestTableSQL},
		// The streets with most addresses go in first: FTS5 returns matches in
		// rowid order, so a prefix that matches thousands lists those first.
		// A street's postcode is the commonest among its addresses.
		// LOCALITY.primary_postcode is mostly empty, so it cannot be used.
		{"fill suggest_idx", `
			INSERT INTO suggest_idx (street_locality_pid, locality_pid, street_name, street_type, locality_name, postcode, state)
			WITH per_postcode AS (
				SELECT street_locality_pid AS pid, COALESCE(postcode, '') AS postcode, COUNT(*) AS n
				FROM ADDRESS_DETAIL GROUP BY 1, 2
			), per_street AS (
				SELECT pid, postcode,
				       SUM(n) OVER (PARTITION BY pid) AS total,
				       ROW_NUMBER() OVER (PARTITION BY pid ORDER BY postcode = '', n DESC, postcode) AS pick
				FROM per_postcode
			)
			SELECT sl.street_locality_pid, l.locality_pid, upper(sl.street_name),
			       upper(COALESCE(sl.street_type_code, '')), upper(l.locality_name),
			       COALESCE(p.postcode, ''), st.state_abbreviation
			FROM STREET_LOCALITY sl
			JOIN LOCALITY l ON l.locality_pid = sl.locality_pid
			JOIN STATE st ON st.state_pid = l.state_pid
			LEFT JOIN per_street p ON p.pid = sl.street_locality_pid AND p.pick = 1
			WHERE (sl.date_retired IS NULL OR sl.date_retired = '')
			  AND (l.date_retired IS NULL OR l.date_retired = '')
			  AND sl.street_name <> '' AND l.locality_name <> ''
			ORDER BY COALESCE(p.total, 0) DESC, sl.street_locality_pid`},
	} {
		if _, err := tx.Exec(s.sql); err != nil {
			return fmt.Errorf("%s: %w", s.name, err)
		}
	}
	return tx.Commit()
}
