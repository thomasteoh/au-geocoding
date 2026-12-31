//! How the website presents itself: name, colour, images and a contact link. Kept with the keys, set on the
//! administration pages or with `geoau brand`. The attribution the data licences ask for is always shown.
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension};

pub const MOST: usize = 256 << 10;
#[derive(Clone, PartialEq)]
pub struct Brand {
    pub name: String,
    /// The accent colour, as six hex digits
    pub colour: Option<String>,
    /// An address people can get help at: https, http or mailto
    pub contact: Option<String>,
    pub logo: Option<Image>,
    pub icon: Option<Image>,
}
#[derive(Clone, PartialEq)]
pub struct Image {
    pub kind: &'static str,
    pub bytes: Vec<u8>,
    /// Changes with the image, so that browsers may keep it.
    pub tag: String,
}
impl Default for Brand {
    fn default() -> Self {
        Self { name: "geoau".into(), colour: None, contact: None, logo: None, icon: None }
    }
}
impl Image {
    /// The kind is worked out from the content, whatever the file is called.
    pub fn new(b: Vec<u8>) -> Result<Self> {
        ensure!(b.len() <= MOST, "The image is larger than {} KB.", MOST >> 10);
        let head = String::from_utf8_lossy(&b[..b.len().min(1024)]).to_lowercase();
        let kind = if b.starts_with(b"\x89PNG\r\n\x1a\n") {
            "image/png"
        } else if b.starts_with(b"\xff\xd8\xff") {
            "image/jpeg"
        } else if b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP") {
            "image/webp"
        } else if head.contains("<svg") && std::str::from_utf8(&b).is_ok() {
            "image/svg+xml"
        } else {
            bail!("The image must be an SVG, PNG, WebP or JPEG file.")
        };
        Ok(Self { kind, tag: tag(&b), bytes: b })
    }
}
/// Part of the address of a file, so that a change to it is seen at once although browsers keep copies.
pub fn tag(b: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(b)[..6].iter().map(|x| format!("{x:02x}")).collect()
}
pub fn tables(c: &Connection) -> Result<()> {
    Ok(c.execute_batch("CREATE TABLE IF NOT EXISTS brand(key TEXT PRIMARY KEY, value BLOB NOT NULL) WITHOUT ROWID;")?)
}
pub fn load(c: &Connection) -> Result<Brand> {
    let get = |k: &str| -> Result<Option<Vec<u8>>> {
        Ok(c.query_row("SELECT CAST(value AS BLOB) FROM brand WHERE key=?", [k], |r| r.get(0)).optional()?)
    };
    let text = |k: &str| Ok::<_, anyhow::Error>(get(k)?.and_then(|b| String::from_utf8(b).ok()));
    let image = |k: &str| Ok::<_, anyhow::Error>(get(k)?.and_then(|b| Image::new(b).ok()));
    Ok(Brand {
        name: text("name")?.unwrap_or_else(|| Brand::default().name),
        colour: text("colour")?,
        contact: text("contact")?,
        logo: image("logo")?,
        icon: image("icon")?,
    })
}
/// Checks and stores one part. Nothing at all puts back the default.
pub fn set(c: &Connection, key: &str, value: &[u8]) -> Result<()> {
    let text = || Ok::<_, anyhow::Error>(std::str::from_utf8(value).context("The text is not UTF-8.")?.trim());
    let v = match key {
        "logo" | "icon" => value.to_vec(),
        _ => text()?.as_bytes().to_vec(),
    };
    if v.is_empty() {
        c.execute("DELETE FROM brand WHERE key=?", [key])?;
        return Ok(());
    }
    match key {
        "name" => {
            ensure!(text()?.chars().count() <= 60 && !text()?.chars().any(char::is_control), "The name must be at most 60 characters.")
        }
        "colour" => ensure!(rgb(text()?).is_some(), "The colour must look like #00573f."),
        "contact" => ensure!(
            ["https://", "http://", "mailto:"].iter().any(|p| text().is_ok_and(|t| t.starts_with(p) && t.len() > p.len()))
                && text()?.len() <= 300
                && !text()?.chars().any(|c| c.is_whitespace() || c.is_control()),
            "The contact link must start with https:// or mailto:."
        ),
        "logo" | "icon" => _ = Image::new(v.clone())?,
        _ => bail!("no such setting: {key}"),
    }
    c.execute("INSERT INTO brand VALUES(?,?) ON CONFLICT DO UPDATE SET value=excluded.value", rusqlite::params![key, v])?;
    Ok(())
}
type Rgb = [f64; 3];
fn rgb(s: &str) -> Option<Rgb> {
    let s = s.strip_prefix('#').filter(|s| s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let at = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).ok().map(f64::from);
    Some([at(0)?, at(2)?, at(4)?])
}
/// Contrast between two colours, as WCAG defines it: from 1 to 21.
fn contrast(a: Rgb, b: Rgb) -> f64 {
    let lum = |c: Rgb| {
        let l = c.map(|x| x / 255.0).map(|x| if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) });
        0.2126 * l[0] + 0.7152 * l[1] + 0.0722 * l[2]
    };
    let (a, b) = (lum(a), lum(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}
/// The colour, moved towards black or white until text in it can be read on the background.
fn readable(c: Rgb, on: &[Rgb], towards: f64) -> Rgb {
    let mix = |t: f64| c.map(|x| (x + (towards - x) * t).round());
    (0..=20).map(|i| mix(i as f64 / 20.0)).find(|m| on.iter().all(|b| contrast(*m, *b) >= 4.5)).unwrap_or([towards; 3])
}
/// Added to the end of the style sheet.
pub fn css(colour: Option<&str>) -> String {
    let Some(c) = colour.and_then(rgb) else { return String::new() };
    let hex = |c: Rgb| format!("#{:02x}{:02x}{:02x}", c[0] as u8, c[1] as u8, c[2] as u8);
    let set = |link: Rgb| {
        let on = if contrast(link, [255.0; 3]) >= 4.5 { "#fff" } else { "#000" };
        format!(":root{{--link:{l};--accent:{l};--on-accent:{on}}}", l = hex(link))
    };
    // The page and the soft panels, as site.css has them.
    let light = set(readable(c, &[[255.0; 3], [241.0, 245.0, 243.0]], 0.0));
    let dark = set(readable(c, &[[15.0, 22.0, 20.0], [24.0, 34.0, 31.0]], 255.0));
    format!("{light}@media(prefers-color-scheme:dark){{{dark}}}")
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn any_colour_can_be_read() {
        for c in ["#000000", "#ffffff", "#ffff00", "#ff0000", "#0000ff", "#00573f", "#808080", "#123456"] {
            let c = rgb(c).unwrap();
            for (on, to) in [([255.0; 3], 0.0), ([15.0, 22.0, 20.0], 255.0)] {
                let l = readable(c, &[on], to);
                assert!(contrast(l, on) >= 4.5);
                assert!(contrast(l, [255.0; 3]) >= 4.5 || contrast(l, [0.0; 3]) >= 4.5);
            }
        }
        assert_eq!(css(Some("red;}")), "");
    }
    #[test]
    fn only_sound_values() {
        let c = Connection::open_in_memory().unwrap();
        tables(&c).unwrap();
        for (k, v) in [
            ("name", "x".repeat(61)),
            ("colour", "red".into()),
            ("contact", "javascript:alert(1)".into()),
            ("logo", "<html>".into()),
            ("other", "x".into()),
        ] {
            assert!(set(&c, k, v.as_bytes()).is_err(), "{k}");
        }
        for (k, v) in [
            ("name", " Acme "),
            ("colour", "#ABCDEF"),
            ("contact", "mailto:help@example.com"),
            ("logo", "<svg xmlns='http://www.w3.org/2000/svg'/>"),
        ] {
            set(&c, k, v.as_bytes()).unwrap();
        }
        let b = load(&c).unwrap();
        assert_eq!((b.name.as_str(), b.logo.unwrap().kind), ("Acme", "image/svg+xml"));
        set(&c, "name", b"").unwrap();
        assert_eq!(load(&c).unwrap().name, "geoau");
    }
}
