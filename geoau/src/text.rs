//! Text rules shared by the builder and the search, so both sides spell things the same way.
use rustc_hash::FxHasher;
use std::hash::Hasher;

/// Upper-cases, drops apostrophes and full stops, turns other punctuation into spaces.
/// `/`, `-` and `,` survive as their own tokens when `keep` is set (needed for "3/15-17").
pub fn tokens(s: &str, keep: bool) -> Vec<String> {
    let mut o = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            'a'..='z' => o.push(c.to_ascii_uppercase()),
            'A'..='Z' | '0'..='9' => o.push(c),
            '\'' | '’' | '`' | '.' => {}
            '&' => o.push_str(" AND "),
            '/' | '-' | ',' if keep => {
                o.push(' ');
                o.push(c);
                o.push(' ');
            }
            '–' | '—' if keep => o.push_str(" - "),
            _ => o.push(' '),
        }
    }
    o.split_ascii_whitespace().map(|w| canon(w).to_string()).collect()
}

/// One spelling for words people write several ways. Applied to the data and the query alike.
pub fn canon(w: &str) -> &str {
    match w {
        "SAINT" => "ST",
        "MT" => "MOUNT",
        "NTH" => "NORTH",
        "STH" => "SOUTH",
        "FT" => "FORT",
        "FIRST" => "1ST",
        "SECOND" => "2ND",
        "THIRD" => "3RD",
        "FOURTH" => "4TH",
        "FIFTH" => "5TH",
        "SIXTH" => "6TH",
        "SEVENTH" => "7TH",
        "EIGHTH" => "8TH",
        "NINTH" => "9TH",
        "TENTH" => "10TH",
        _ => w,
    }
}

pub fn norm(s: &str) -> String {
    tokens(s, false).join(" ")
}

/// "ST KILDA" -> "St Kilda", "MCDONALD" -> "McDonald".
pub fn title(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for (i, w) in s.split(' ').enumerate() {
        if i > 0 {
            o.push(' ');
        }
        if i > 0 && matches!(w, "OF" | "THE" | "AND" | "ON" | "VIA") {
            o.push_str(&w.to_lowercase());
            continue;
        }
        let mut up = true;
        let mc = w.len() > 4 && w.starts_with("MC");
        for (j, c) in w.chars().enumerate() {
            if up || (mc && j == 2) {
                o.push(c);
            } else {
                o.extend(c.to_lowercase());
            }
            up = !c.is_alphanumeric() && !(c == '\'' && j + 2 == w.chars().count());
        }
    }
    o
}

const EXTRA_TYPES: &[(&str, &str)] = &[
    ("STR", "STREET"),
    ("AVE", "AVENUE"),
    ("DRV", "DRIVE"),
    ("CR", "CRESCENT"),
    ("CRS", "CRESCENT"),
    ("CRES", "CRESCENT"),
    ("BLVD", "BOULEVARD"),
    ("BVD", "BOULEVARD"),
    ("CRT", "COURT"),
    ("GRV", "GROVE"),
    ("GVE", "GROVE"),
    ("GR", "GROVE"),
    ("SQR", "SQUARE"),
    ("PKY", "PARKWAY"),
    ("PKWY", "PARKWAY"),
    ("PWY", "PARKWAY"),
    ("ESPL", "ESPLANADE"),
    ("HIWAY", "HIGHWAY"),
    ("HWAY", "HIGHWAY"),
    ("TER", "TERRACE"),
    ("TERR", "TERRACE"),
    ("CIR", "CIRCLE"),
    ("TRK", "TRACK"),
    ("LA", "LANE"),
    ("BOULEVARDE", "BOULEVARD"),
    ("STEET", "STREET"),
    ("STRET", "STREET"),
    ("STREEET", "STREET"),
    ("RAOD", "ROAD"),
];
/// Abbreviations that G-NAF does not list, or lists differently.
pub fn extra_types() -> &'static [(&'static str, &'static str)] {
    EXTRA_TYPES
}

pub fn direction(w: &str) -> Option<&'static str> {
    Some(match w {
        "N" | "NORTH" => "NORTH",
        "S" | "SOUTH" => "SOUTH",
        "E" | "EAST" => "EAST",
        "W" | "WEST" => "WEST",
        "NE" => "NORTH EAST",
        "NW" => "NORTH WEST",
        "SE" => "SOUTH EAST",
        "SW" => "SOUTH WEST",
        "EXT" | "EXTENSION" => "EXTENSION",
        "OFF" => "OFF",
        "UPPER" => "UPPER",
        "LOWER" => "LOWER",
        "CENTRAL" => "CENTRAL",
        _ => return None,
    })
}

pub const STATES: [&str; 9] = ["ACT", "NSW", "NT", "OT", "QLD", "SA", "TAS", "VIC", "WA"];
pub const PIDS: [&str; 9] = ["GAACT", "GANSW", "GANT_", "GAOT_", "GAQLD", "GASA_", "GATAS", "GAVIC", "GAWA_"];
pub fn state(w: &str) -> Option<u8> {
    STATES.iter().position(|s| *s == w).map(|i| i as u8)
}
/// Reads a state at the end of the words, abbreviated or in full. Returns it and how many words it used.
pub fn state_tail(w: &[String]) -> Option<(u8, usize)> {
    const FULL: [(&str, u8); 9] = [
        ("AUSTRALIAN CAPITAL TERRITORY", 0),
        ("NEW SOUTH WALES", 1),
        ("NORTHERN TERRITORY", 2),
        ("QUEENSLAND", 4),
        ("SOUTH AUSTRALIA", 5),
        ("TASMANIA", 6),
        ("VICTORIA", 7),
        ("WESTERN AUSTRALIA", 8),
        ("N S W", 1),
    ];
    let last = w.last()?;
    if let Some(s) = state(last) {
        return Some((s, 1));
    }
    FULL.iter().find_map(|(n, s)| {
        let k = n.split(' ').count();
        (w.len() >= k && w[w.len() - k..].join(" ") == *n).then_some((*s, k))
    })
}
/// The state whose postcode range holds pc.
pub fn pc_state(pc: u16) -> Option<u8> {
    Some(match pc {
        200..=299 | 2600..=2618 | 2900..=2920 => 0,
        800..=999 => 2,
        1000..=2999 => 1,
        3000..=3999 | 8000..=8999 => 7,
        4000..=4999 | 9000..=9999 => 4,
        5000..=5999 => 5,
        6000..=6999 => 8,
        7000..=7999 => 6,
        _ => return None,
    })
}

pub fn hash(b: &[u8]) -> u32 {
    let mut h = FxHasher::default();
    h.write(b);
    (h.finish() >> 20) as u32
}
/// Hashes of a word and of every string made by deleting one of its letters.
pub fn deletions(s: &[u8], out: &mut Vec<u32>) {
    out.clear();
    out.push(hash(s));
    let mut t = Vec::with_capacity(s.len());
    for i in 0..s.len() {
        t.clear();
        t.extend_from_slice(&s[..i]);
        t.extend_from_slice(&s[i + 1..]);
        out.push(hash(&t));
    }
    out.sort_unstable();
    out.dedup();
}
/// Edits (insert, delete, replace, swap neighbours) between a and b, or max+1 when there are more than max.
pub fn edits(a: &[u8], b: &[u8], max: usize) -> usize {
    if a.len().abs_diff(b.len()) > max || a.len() > 62 || b.len() > 62 {
        return max + 1;
    }
    let (mut p2, mut p, mut c) = ([0u8; 64], [0u8; 64], [0u8; 64]);
    for (j, x) in p.iter_mut().enumerate() {
        *x = j as u8;
    }
    for i in 1..=a.len() {
        c[0] = i as u8;
        let mut m = c[0];
        for j in 1..=b.len() {
            let mut v = (p[j] + 1).min(c[j - 1] + 1).min(p[j - 1] + (a[i - 1] != b[j - 1]) as u8);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                v = v.min(p2[j - 2] + 1);
            }
            c[j] = v;
            m = m.min(v);
        }
        if m as usize > max {
            return max + 1;
        }
        p2 = p;
        p = c;
    }
    (p[b.len()] as usize).min(max + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn words() {
        assert_eq!(tokens("3/15-17 O'Connell St.", true), ["3", "/", "15", "-", "17", "OCONNELL", "ST"]);
        assert_eq!(norm("Saint Kilda"), "ST KILDA");
        assert_eq!(title("MCDONALD'S ISLE OF CAPRI"), "McDonald's Isle of Capri");
        assert_eq!(title("DRAKE-BROCKMAN"), "Drake-Brockman");
    }
    #[test]
    fn distance() {
        assert_eq!(edits(b"COLLNIS", b"COLLINS", 2), 1);
        assert_eq!(edits(b"ABC", b"XYZ", 1), 2);
    }
    #[test]
    fn states() {
        let w = |s: &str| tokens(s, false);
        assert_eq!(state_tail(&w("RICHMOND VICTORIA")), Some((7, 1)));
        assert_eq!(state_tail(&w("RICHMOND NEW SOUTH WALES")), Some((1, 3)));
        assert_eq!(pc_state(2600), Some(0));
    }
}
