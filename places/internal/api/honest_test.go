package api

import (
	"context"
	"database/sql"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"auplaces/internal/schema"
	"ausystem/shared/contract"
	"ausystem/shared/normalise"
)

func honestDB(t *testing.T) *sql.DB {
	return memDB(t, schema.SchemaSQL, schema.AliasSchemaSQL,
		`INSERT INTO address (gnaf_pid, street_number, street_name, street_type, locality_name, state, postcode, latitude, longitude, confidence, geocode_rel) VALUES
			('M30', '30', 'COLLINS', 'STREET', 'MELBOURNE', 'VIC', '3000', -37.81, 144.96, 2, 6),
			('M36', '36', 'COLLINS', 'STREET', 'MELBOURNE', 'VIC', '3000', -37.83, 144.98, 2, 6),
			('M40', '40', 'COLLINS', 'STREET', 'MELBOURNE', 'VIC', '3000', -37.82, 144.97, 2, 6),
			('W1', '1', 'HAMILTON SMITH', 'DRIVE', 'WODONGA', 'VIC', '3690', -36.12, 146.88, 2, 6),
			('R1', '124', 'HIGHETT', 'STREET', 'RICHMOND', 'VIC', '3121', -37.82, 145.00, 2, 6),
			('RN', '9', 'BOSWORTH', 'STREET', 'RICHMOND', 'NSW', '2753', -33.60, 150.75, 2, 6),
			('E12', '12', 'MAIN', 'STREET', 'EARLWOOD', 'NSW', '2206', -33.92, 151.12, 2, 6),
			('B12', '12', 'MAIN', 'STREET', 'BACCHUS MARSH', 'VIC', '3340', -37.67, 144.43, 2, 6),
			('B14', '14', 'MAIN', 'STREET', 'BACCHUS MARSH', 'VIC', '3340', -37.67, 144.43, 2, 6)`,
		`INSERT INTO addr_range VALUES ('COLLINS', 'MELBOURNE', 40, 48, 'M40')`,
		`INSERT INTO addr_trgm (gnaf_pid, street_number, street_name, locality_name, state, postcode)
			SELECT gnaf_pid, street_number, street_name, locality_name, state, postcode FROM address`)
}

func resolveText(db *sql.DB, q string) (contract.ResolveResponse, error) {
	n := normalise.Normalise(q)
	return Resolve(context.Background(), db, contract.ResolveRequest{Kind: contract.KindAddress,
		Generate: n.Generate, Score: n.Tokens, State: n.State, Postcode: n.Postcode, Limit: 5})
}

// A house number that does not exist must not come back as a different one.
func TestMissingNumberAnswersAtTheStreet(t *testing.T) {
	db := honestDB(t)
	for _, c := range []struct{ q, text, precision, number, street string }{
		{"36 Collins St Melbourne VIC", "36 COLLINS STREET, MELBOURNE VIC 3000", "address", "exact", "exact"},
		{"36 Colins St Melbourne VIC", "36 COLLINS STREET, MELBOURNE VIC 3000", "address", "exact", "near"},
		{"9999 Collins St Melbourne VIC 3000", "COLLINS STREET, MELBOURNE VIC 3000", "street", "none", "exact"},
		{"3 Collins St Melbourne", "COLLINS STREET, MELBOURNE VIC 3000", "street", "none", "exact"},
		{"44 Collins St Melbourne", "40-48 COLLINS STREET, MELBOURNE VIC 3000", "address", "range", "exact"},
		{"12 Smith St Wodonga VIC 3690", "", "", "", ""}, // not 1 HAMILTON SMITH DRIVE
		{"12 High St Richmond NSW", "", "", "", ""},      // not 124 HIGHETT STREET, VIC
		{"30 Main St Richmond", "", "", "", ""},          // no such street there
		{"12 Main St", "12 MAIN STREET, EARLWOOD NSW 2206", "address", "exact", "exact"},
		{"12 Main St VIC", "12 MAIN STREET, BACCHUS MARSH VIC 3340", "address", "exact", "exact"},
		{"12 Main St 3340", "12 MAIN STREET, BACCHUS MARSH VIC 3340", "address", "exact", "exact"},
		{"12 Mian St VIC", "12 MAIN STREET, BACCHUS MARSH VIC 3340", "address", "exact", "near"},
		{"14 Main St NSW", "MAIN STREET, EARLWOOD NSW 2206", "street", "none", "exact"},
		{"99 Main St 3340", "MAIN STREET, BACCHUS MARSH VIC 3340", "street", "none", "exact"},
	} {
		resp, err := resolveText(db, c.q)
		if c.text == "" {
			if err == nil {
				t.Errorf("%s: got %s, want no answer", c.q, resp.Candidates[0].Text)
			}
			continue
		}
		if err != nil || len(resp.Candidates) == 0 {
			t.Errorf("%s: %v", c.q, err)
			continue
		}
		top := resp.Candidates[0]
		if top.Text != c.text || string(top.Precision) != c.precision || top.Match == nil ||
			top.Match.Number != c.number || top.Match.Street != c.street {
			t.Errorf("%s: got %s (%s) %+v", c.q, top.Text, top.Precision, top.Match)
		}
		for _, o := range resp.Candidates {
			if o.Precision == contract.PrecisionAddress && o.Match.Number == contract.MatchNone {
				t.Errorf("%s: also returned %s", c.q, o.Text)
			}
		}
	}
	resp, _ := resolveText(db, "3 Collins St Melbourne")
	if p := resp.Candidates[0].Point; p.Lat > -37.819 || p.Lat < -37.821 {
		t.Errorf("street centre = %v, want the average of its addresses", p)
	}
}

func TestStructuredComponents(t *testing.T) {
	db := honestDB(t)
	for _, c := range []struct {
		in   contract.AddressComponents
		text string
	}{
		{contract.AddressComponents{Locality: "richmond", State: "nsw"}, "RICHMOND NSW 2753"},
		{contract.AddressComponents{Locality: "richmond", Postcode: "3121"}, "RICHMOND VIC 3121"},
		{contract.AddressComponents{Postcode: "3000"}, "VIC 3000"},
		{contract.AddressComponents{StreetNumber: "36", StreetName: "collins", StreetType: "street", Locality: "melbourne", State: "victoria"},
			"36 COLLINS STREET, MELBOURNE VIC 3000"},
		{contract.AddressComponents{StreetNumber: "36-38", StreetName: "collins", StreetType: "street", Locality: "melbourne"},
			"36 COLLINS STREET, MELBOURNE VIC 3000"},
	} {
		resp, err := Resolve(context.Background(), db, contract.ResolveRequest{Kind: contract.KindAddress, Components: &c.in, Limit: 5})
		if err != nil || len(resp.Candidates) == 0 || resp.Candidates[0].Text != c.text || resp.Candidates[0].MatchScore != 1 {
			t.Errorf("%+v: got %+v, %v; want %s", c.in, resp.Candidates, err, c.text)
		}
	}
}

func TestSuggestWithoutIndexIsAnError(t *testing.T) {
	db := memDB(t, schema.SchemaSQL)
	rec := httptest.NewRecorder()
	SuggestHandler(NewDBProvider(db, "test"))(rec, httptest.NewRequest(http.MethodPost, "/suggest", strings.NewReader(`{"prefix":"collins"}`)))
	if rec.Code != http.StatusServiceUnavailable {
		t.Errorf("status %d, want 503", rec.Code)
	}
}
