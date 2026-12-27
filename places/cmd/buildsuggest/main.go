// buildsuggest adds the lookup tables the server needs beside address: the
// autocomplete index (PR-7.1, PR-7.2), the street number index and the
// number-range table (see internal/schema/lookup.go). Run it after buildaddr;
// verify refuses a dataset without them.
//
// The autocomplete index is over street+locality, NOT full addresses (S-13): a
// flat prefix over every address is too slow and unusable ("STATION STREET"
// occurs in 139 Victorian localities). Each entry carries its own locality and
// postcode, so it is unambiguous, and the G-NAF handles that make selecting it
// an exact lookup rather than a re-parse (PR-7.6).
package main

import (
	"flag"
	"fmt"
	"log"

	_ "modernc.org/sqlite"

	"auplaces/internal/schema"
)

func main() {
	dbPath := flag.String("db", "data/vic.db", "SQLite DB path; refused while a server has it open")
	flag.Parse()

	db, release, err := schema.OpenWriter(*dbPath)
	if err != nil {
		log.Fatalf("open: %v", err)
	}
	defer release()
	defer db.Close()

	if err := schema.BuildLookups(db); err != nil {
		log.Fatalf("build: %v", err)
	}
	for _, tbl := range []string{"suggest_idx", "addr_range"} {
		var n int
		if err := db.QueryRow(`SELECT count(*) FROM ` + tbl).Scan(&n); err != nil {
			log.Fatalf("count %s: %v", tbl, err)
		}
		fmt.Printf("%s rows: %d\n", tbl, n)
	}
}
