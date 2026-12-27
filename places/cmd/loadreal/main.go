// loadreal builds the national SQLite DB from the actual G-NAF PSV files.
// It creates the schema (port of create_tables_ansi.sql), loads all states'
// Standard PSVs + Authority Code tables, creates the address_view.sql port,
// and materialises the flattened view as the matching table. Then it reports
// the row counts — the real-data exit numbers.
package main

import (
	"database/sql"
	"flag"
	"fmt"
	"log"
	"os"
	"path/filepath"
	"strings"

	_ "modernc.org/sqlite"

	"auplaces/internal/schema"
)

// states are the G-NAF standard PSV prefixes. All nine are present in the
// national release; OT is the external territories (Jervis Bay etc.).
var states = []string{"ACT", "NSW", "NT", "OT", "QLD", "SA", "TAS", "VIC", "WA"}

// releaseDir is the G-NAF release directory inside the extraction root. This
// tracks the release actually downloaded; bump it when a new quarterly
// release is staged.
const releaseDir = "G-NAF NOVEMBER 2026"

func main() {
	dbPath := flag.String("db", "data/vic.db", "SQLite DB path")
	base := flag.String("base", "data/G-NAF", "G-NAF extraction root")
	statesFlag := flag.String("states", "", "comma-separated state prefixes to load (default: all nine). R1.2 subset builds record which states they contain.")
	aliasesOnly := flag.Bool("aliases-only", false, "(re)load only the alias tables into an existing DB, leaving the rest as it is")
	flag.Parse()

	// The states to load. An empty -states loads all nine; a subset honours
	// R1.2 and is what lets a developer validate a state's pipeline cheaply
	// (e.g. -states ACT) before committing to a national run.
	var loadStates []string
	if *statesFlag != "" {
		for _, s := range strings.Split(*statesFlag, ",") {
			s = strings.TrimSpace(s)
			if s != "" {
				loadStates = append(loadStates, s)
			}
		}
	} else {
		loadStates = states
	}

	// The build file is a staging file (never the serving one), so a bulk
	// loader may set journal_mode=OFF/synchronous=OFF per connection (R1.4).
	// OpenWriterBulk applies them via the DSN so every pooled connection is
	// fast — a db.Exec PRAGMA reaches only the one connection that ran it,
	// which would leave the rest journaling. It also takes the exclusive lock
	// and refuses a file a server is serving.
	db, release, err := schema.OpenWriterBulk(*dbPath)
	if err != nil {
		log.Fatalf("open: %v", err)
	}
	defer release()
	defer db.Close()

	if *aliasesOnly {
		if err := loadAliases(db, *base, loadStates); err != nil {
			log.Fatalf("aliases: %v", err)
		}
		return
	}

	// Create schema. Drop existing tables first (the loader re-runs can leave
	// partial data; the PK constraints then fail on reload).
	if _, err := db.Exec(schema.DropSchemaSQL); err != nil {
		log.Fatalf("drop schema: %v", err)
	}
	if _, err := db.Exec(schema.RealSchemaSQL); err != nil {
		log.Fatalf("schema: %v", err)
	}
	fmt.Println("schema created (dropped + recreated)")

	// Load Authority Code lookup tables (small, shared across states).
	authBase := filepath.Join(*base, releaseDir, "Authority Code")
	for _, t := range []struct{ file, table, cols string }{
		{"Authority_Code_FLAT_TYPE_AUT_psv.psv", "FLAT_TYPE_AUT", "code,name,description"},
		{"Authority_Code_LEVEL_TYPE_AUT_psv.psv", "LEVEL_TYPE_AUT", "code,name,description"},
		{"Authority_Code_STREET_SUFFIX_AUT_psv.psv", "STREET_SUFFIX_AUT", "code,name,description"},
		{"Authority_Code_STREET_CLASS_AUT_psv.psv", "STREET_CLASS_AUT", "code,name,description"},
		{"Authority_Code_STREET_TYPE_AUT_psv.psv", "STREET_TYPE_AUT", "code,name,description"},
		{"Authority_Code_GEOCODE_TYPE_AUT_psv.psv", "GEOCODE_TYPE_AUT", "code,name,description"},
		{"Authority_Code_GEOCODED_LEVEL_TYPE_AUT_psv.psv", "GEOCODED_LEVEL_TYPE_AUT", "code,name,description"},
	} {
		p := filepath.Join(authBase, t.file)
		if err := schema.LoadPSV(db, p, t.table, strings.Split(t.cols, ","), true); err != nil {
			log.Fatalf("auth %s: %v", t.table, err)
		}
		fmt.Printf("  loaded %s\n", t.table)
	}

	// Load all states' Standard PSVs (the join tables). Column order per the
	// DDL. G-NAF PIDs are nationally unique, so loading every state into one
	// DB is safe — the ADDRESS_VIEW join keys on PID.
	stdBase := filepath.Join(*base, releaseDir, "Standard")
	stdTables := []struct{ suffix, table, cols string }{
		{"ADDRESS_DETAIL_psv.psv", "ADDRESS_DETAIL", "address_detail_pid,date_created,date_last_modified,date_retired,building_name,lot_number_prefix,lot_number,lot_number_suffix,flat_type_code,flat_number_prefix,flat_number,flat_number_suffix,level_type_code,level_number_prefix,level_number,level_number_suffix,number_first_prefix,number_first,number_first_suffix,number_last_prefix,number_last,number_last_suffix,street_locality_pid,location_description,locality_pid,alias_principal,postcode,private_street,legal_parcel_id,confidence,address_site_pid,level_geocoded_code,property_pid,gnaf_property_pid,primary_secondary"},
		{"ADDRESS_DEFAULT_GEOCODE_psv.psv", "ADDRESS_DEFAULT_GEOCODE", "address_default_geocode_pid,date_created,date_retired,address_detail_pid,geocode_type_code,longitude,latitude"},
		{"STREET_LOCALITY_psv.psv", "STREET_LOCALITY", "street_locality_pid,date_created,date_retired,street_class_code,street_name,street_type_code,street_suffix_code,locality_pid,gnaf_street_pid,gnaf_street_confidence,gnaf_reliability_code"},
		{"LOCALITY_psv.psv", "LOCALITY", "locality_pid,date_created,date_retired,locality_name,primary_postcode,locality_class_code,state_pid,gnaf_locality_pid,gnaf_reliability_code"},
		{"STATE_psv.psv", "STATE", "state_pid,date_created,date_retired,state_name,state_abbreviation"},
	}
	for _, st := range loadStates {
		for _, t := range stdTables {
			p := filepath.Join(stdBase, st+"_"+t.suffix)
			if _, err := os.Stat(p); os.IsNotExist(err) {
				log.Fatalf("missing %s (extract it first)", p)
			}
			if err := schema.LoadPSV(db, p, t.table, strings.Split(t.cols, ","), true); err != nil {
				log.Fatalf("load %s: %v", t.table, err)
			}
			fmt.Printf("  loaded %s (%s)\n", t.table, st)
		}
	}

	if err := loadAliases(db, *base, loadStates); err != nil {
		log.Fatalf("aliases: %v", err)
	}

	// Create the view port.
	if _, err := db.Exec(schema.RealViewSQL); err != nil {
		log.Fatalf("view: %v", err)
	}
	fmt.Println("view created (address_view.sql port)")

	// Verify the view works: count rows.
	var n int
	if err := db.QueryRow(`SELECT count(*) FROM ADDRESS_VIEW`).Scan(&n); err != nil {
		log.Fatalf("view count: %v", err)
	}
	fmt.Printf("ADDRESS_VIEW rows: %d\n", n)
}

// aliasTables are the G-NAF alias PSVs, in DDL column order. The per-state
// Standard tables are loaded for every state; the Authority Code tables are
// shared.
var aliasTables = []struct{ dir, file, table, cols string }{
	{"Authority Code", "Authority_Code_LOCALITY_ALIAS_TYPE_AUT_psv.psv", "LOCALITY_ALIAS_TYPE_AUT", "code,name,description"},
	{"Authority Code", "Authority_Code_STREET_LOCALITY_ALIAS_TYPE_AUT_psv.psv", "STREET_LOCALITY_ALIAS_TYPE_AUT", "code,name,description"},
	{"Authority Code", "Authority_Code_ADDRESS_ALIAS_TYPE_AUT_psv.psv", "ADDRESS_ALIAS_TYPE_AUT", "code,name,description"},
	{"Standard", "LOCALITY_ALIAS_psv.psv", "LOCALITY_ALIAS", "locality_alias_pid,date_created,date_retired,locality_pid,name,postcode,alias_type_code,state_pid"},
	{"Standard", "STREET_LOCALITY_ALIAS_psv.psv", "STREET_LOCALITY_ALIAS", "street_locality_alias_pid,date_created,date_retired,street_locality_pid,street_name,street_type_code,street_suffix_code,alias_type_code"},
	{"Standard", "ADDRESS_ALIAS_psv.psv", "ADDRESS_ALIAS", "address_alias_pid,date_created,date_retired,principal_pid,alias_pid,alias_type_code,alias_comment"},
}

// loadAliases replaces the raw alias tables. buildaddr derives the serving
// alias tables from them; a dataset loaded without them still builds, with no
// aliases. loadStates is the subset to load (a -states subset loads only those
// states' alias tables).
func loadAliases(db *sql.DB, base string, loadStates []string) error {
	if _, err := db.Exec(schema.DropAliasRawSchemaSQL); err != nil {
		return err
	}
	if _, err := db.Exec(schema.AliasRawSchemaSQL); err != nil {
		return err
	}
	for _, t := range aliasTables {
		if t.dir == "Authority Code" {
			p := filepath.Join(base, releaseDir, t.dir, t.file)
			if err := schema.LoadPSV(db, p, t.table, strings.Split(t.cols, ","), true); err != nil {
				return fmt.Errorf("load %s: %w", t.table, err)
			}
			continue
		}
		for _, st := range loadStates {
			p := filepath.Join(base, releaseDir, t.dir, st+"_"+t.file)
			if err := schema.LoadPSV(db, p, t.table, strings.Split(t.cols, ","), true); err != nil {
				return fmt.Errorf("load %s: %w", t.table, err)
			}
		}
	}
	return nil
}
