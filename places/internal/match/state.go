package match

// States: a national dataset holds hundreds of locality names in more than one
// state (RICHMOND is in five), so the state a query names, or implies by its
// postcode, has to decide which one it means.

import (
	"sort"
	"strconv"
	"strings"
)

// stateNames maps the geocoder's state hint (the full name) to the
// abbreviation the dataset stores.
var stateNames = map[string]string{
	"NEW SOUTH WALES": "NSW", "VICTORIA": "VIC", "QUEENSLAND": "QLD",
	"SOUTH AUSTRALIA": "SA", "WESTERN AUSTRALIA": "WA", "TASMANIA": "TAS",
	"NORTHERN TERRITORY": "NT", "AUSTRALIAN CAPITAL TERRITORY": "ACT",
}

// postcodeRanges are the Australian postcode ranges by state, including the
// PO box and large-user ranges (VIC 8000-8999, QLD 9000-9999). ACT's ranges
// sit inside NSW's, so they are listed first.
var postcodeRanges = []struct {
	lo, hi int
	state  string
}{
	{200, 299, "ACT"}, {2600, 2618, "ACT"}, {2900, 2920, "ACT"},
	{1000, 2599, "NSW"}, {2619, 2899, "NSW"}, {2921, 2999, "NSW"},
	{3000, 3999, "VIC"}, {8000, 8999, "VIC"},
	{4000, 4999, "QLD"}, {9000, 9999, "QLD"},
	{5000, 5999, "SA"},
	{6000, 6999, "WA"},
	{7000, 7999, "TAS"},
	{800, 999, "NT"},
}

// PostcodeState returns the state whose range holds a four-digit postcode, or
// "" when none does.
func PostcodeState(pc string) string {
	if len(pc) != 4 {
		return ""
	}
	n, err := strconv.Atoi(pc)
	if err != nil {
		return ""
	}
	for _, r := range postcodeRanges {
		if n >= r.lo && n <= r.hi {
			return r.state
		}
	}
	return ""
}

// StateAbbr is the abbreviation the dataset stores for a state given as an
// abbreviation or a full name, in either case. Unknown text comes back upper
// cased.
func StateAbbr(s string) string {
	up := strings.ToUpper(strings.TrimSpace(s))
	if abbr, ok := stateNames[up]; ok {
		return abbr
	}
	return up
}

// StateOf is the state a query's place is in: the named state, else the state
// its postcode falls in, else "". When the two disagree the named state wins,
// unless only the postcode's state has the locality ("Melbourne NSW 3000").
func (fs *FuzzySet) StateOf(state, postcode, locality string) string {
	named, byPostcode := StateAbbr(state), PostcodeState(postcode)
	if named == "" {
		return byPostcode
	}
	if byPostcode != "" && byPostcode != named && !fs.localityIn(locality, named) && fs.localityIn(locality, byPostcode) {
		return byPostcode
	}
	return named
}

// localityIn reports whether locality is an official name or an alias in state.
func (fs *FuzzySet) localityIn(locality, state string) bool {
	return fs.localityStates[locality][state] || fs.aliasLoc[locality][state] != ""
}

// StatesOf returns the states with an official locality of that name, the
// wanted state alone when it is one of them.
func (fs *FuzzySet) StatesOf(locality, want string) []string {
	in := fs.localityStates[locality]
	if in[want] {
		return []string{want}
	}
	out := make([]string, 0, len(in))
	for s := range in {
		out = append(out, s)
	}
	sort.Strings(out)
	return out
}
