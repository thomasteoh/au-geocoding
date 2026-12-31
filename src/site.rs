//! The website and documentation, built into the program. Docs are Markdown in site/docs.
use crate::brand::{Brand, Image, tag};
use axum::{
    http::{StatusCode, header},
    response::{Html, IntoResponse, Redirect, Response},
};
use pulldown_cmark::{Options, Parser, html};
use std::collections::HashMap;

type Doc = (&'static str, &'static str, &'static str, &'static str);
macro_rules! docs { ($name:ident: $($slug:literal $title:literal $group:literal),* $(,)?) => { const $name: &[Doc] = &[$(($slug, $title, $group, include_str!(concat!("../site/docs/", $slug, ".md")))),*]; } }
docs! {
    DOCS:
    "quickstart" "Quickstart" "Start", "results" "Response format" "Start", "keys" "Authentication and limits" "Start",
    "search" "Search" "Endpoints", "landmarks" "Landmarks and businesses" "Endpoints", "suggest" "Autocomplete" "Endpoints", "reverse" "Reverse geocoding" "Endpoints", "batch" "Batch geocoding" "Endpoints", "suburbs" "Suburbs and postcodes" "Endpoints", "address" "Address by id" "Endpoints", "changes" "Change history" "Endpoints", "feedback" "Feedback" "Endpoints",
    "moving" "Migration" "Reference", "errors" "Errors" "Reference", "data" "Data and licence" "Reference", "privacy" "Logging" "Reference"
}
// For whoever runs the server. Shown on the administration pages only.
docs! {
    MANUALS:
    "running" "Server operation" "Manuals", "admin" "Administration" "Manuals",
}
pub struct Site {
    pages: HashMap<String, String>,
    pub css: String,
    openapi: String,
    pub brand: Brand,
    /// Whether there are administration pages, and so somewhere to read the manuals
    admin: bool,
}
/// What the pages say about the data.
#[derive(Clone)]
pub struct Facts {
    pub count: usize,
    pub landmarks: usize,
    pub release: String,
    /// Whether there are administration pages to link to
    pub admin: bool,
}
pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}
/// The link at the top left: the logo if there is one, and otherwise the name.
pub fn mark(b: &Brand) -> String {
    let name = esc(&b.name);
    let inner = b.logo.as_ref().map_or(name.clone(), |l| format!("<img src=\"/logo?{}\" alt=\"{name}\">", l.tag));
    format!("<a class=\"brand\" href=\"/\">{inner}</a>")
}
/// The address of the browser tab's image.
pub fn icon(b: &Brand) -> String {
    b.icon.as_ref().map_or("/favicon.svg".into(), |i| format!("/icon?{}", i.tag))
}
/// The links beside a page, under their headings. The second form replaces the first on small screens.
pub fn menu<'a>(label: &str, at: &str, links: impl Iterator<Item = (&'a str, String, &'a str)>) -> String {
    let (mut nav, mut g, mut here) = (String::new(), "", "");
    for (group, to, title) in links {
        if group != g {
            g = group;
            nav.push_str(&format!("<h2>{g}</h2>"));
        }
        let now = to == at;
        if now {
            here = title;
        }
        nav.push_str(&format!("<a href=\"{to}\"{}>{title}</a>", if now { " aria-current=\"page\"" } else { "" }));
    }
    format!(
        "<nav class=\"side\" aria-label=\"{label}\">{nav}</nav><details class=\"menu\"><summary>Menu<span>{here}</span></summary><nav aria-label=\"{label}\">{nav}</nav></details>"
    )
}
fn render(md: &str) -> String {
    let mut b = String::new();
    html::push_html(&mut b, Parser::new_ext(md, Options::ENABLE_TABLES));
    // So that a section can be linked to.
    let b = b
        .split("<h2>")
        .enumerate()
        .map(|(i, x)| match x.split_once("</h2>") {
            Some((h, _)) if i > 0 => {
                let id: String = h.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
                format!("<h2 id=\"{id}\">{x}")
            }
            _ => x.to_string(),
        })
        .collect::<String>();
    b.replace("<table>", "<div class=\"wide\"><table>").replace("</table>", "</table></div>")
}
/// A page of the manuals, for the server at this address.
pub fn manual(slug: &str, url: &str) -> Option<String> {
    MANUALS.iter().find(|m| m.0 == slug).map(|m| render(m.3).replace("https://HOST", &esc(url)))
}
impl Site {
    pub fn new(f: &Facts, brand: Brand) -> Self {
        let Facts { count, landmarks, release, admin } = f;
        let css = format!("{}{}", include_str!("../site/site.css"), crate::brand::css(brand.colour.as_deref()));
        let look = tag(css.as_bytes());
        let name = esc(&brand.name);
        let contact = brand.contact.as_ref().map_or(String::new(), |c| format!("<a href=\"{}\">Contact</a>", esc(c)));
        let link = if *admin { "<a href=\"/admin\">Admin</a>" } else { "" };
        let shell = include_str!("../site/shell.html");
        let millions = format!("{:.1} million", *count as f64 / 1e6);
        let fill = |title: &str, class: &str, body: &str| {
            shell
                .replace("{{title}}", title)
                .replace("{{brand}}", &mark(&brand))
                .replace("{{css}}", &look)
                .replace("{{icon}}", &icon(&brand))
                .replace("{{links}}", &format!("{contact}{link}"))
                .replace("{{class}}", class)
                .replace("{{body}}", body)
                .replace("{{count}}", &millions)
                .replace("{{landmarks}}", &format!("{},000", landmarks / 1000))
                .replace("{{release}}", release)
        };
        let mut pages = HashMap::new();
        pages.insert(String::new(), fill(&format!("{name}: Australian address search"), "home", include_str!("../site/home.html")));
        for (slug, title, _, md) in DOCS {
            let nav = menu("Documentation", &format!("/docs/{slug}"), DOCS.iter().map(|d| (d.2, format!("/docs/{}", d.0), d.1)));
            let b = render(md);
            let p = fill(&format!("{title} | {name} docs"), "docs", &format!("{nav}<main id=\"main\" class=\"prose\">{b}</main>"));
            if *slug == "quickstart" {
                pages.insert("docs".into(), p.clone());
            }
            pages.insert(format!("docs/{slug}"), p);
        }
        let title = serde_json::Value::from(brand.name.as_str()).to_string();
        let openapi = include_str!("../site/openapi.json").replacen("\"title\": \"geoau\"", &format!("\"title\": {title}"), 1);
        Self { pages, css, openapi, brand, admin: *admin }
    }
    pub fn page(&self, p: &str) -> Response {
        let p = p.trim_end_matches('/');
        fn file(t: &'static str, b: impl IntoResponse) -> Response {
            ([(header::CONTENT_TYPE, t), (header::CACHE_CONTROL, "public, max-age=300")], b).into_response()
        }
        let image = |i: &Option<Image>| match i {
            // An SVG opened on its own could otherwise run scripts here.
            Some(i) => (
                [(header::CONTENT_SECURITY_POLICY, "default-src 'none'; style-src 'unsafe-inline'; sandbox")],
                file(i.kind, i.bytes.clone()),
            )
                .into_response(),
            None => StatusCode::NOT_FOUND.into_response(),
        };
        match p {
            "site.css" => return file("text/css; charset=utf-8", self.css.clone()),
            "logo" => return image(&self.brand.logo),
            "icon" => return image(&self.brand.icon),
            "site.js" => return file("text/javascript; charset=utf-8", include_str!("../site/site.js")),
            "openapi.json" => return file("application/json", self.openapi.clone()),
            "favicon.svg" => return file("image/svg+xml", include_str!("../site/favicon.svg")),
            _ => {}
        }
        // Where the manuals were up to 1.2.0.
        if let Some(m) = p.strip_prefix("docs/").filter(|m| self.admin && MANUALS.iter().any(|x| x.0 == *m)) {
            return Redirect::to(&format!("/admin/docs/{m}")).into_response();
        }
        match self.pages.get(p) {
            Some(h) => Html(h.clone()).into_response(),
            None => (StatusCode::NOT_FOUND, Html(self.pages[""].replacen("<main", "<p class=\"missing\">Page not found.</p><main", 1)))
                .into_response(),
        }
    }
}
