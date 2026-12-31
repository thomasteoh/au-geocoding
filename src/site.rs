//! The website and documentation, built into the program. Docs are Markdown in site/docs.
use axum::{
    http::{StatusCode, header},
    response::{Html, IntoResponse, Response},
};
use pulldown_cmark::{Options, Parser, html};
use std::collections::HashMap;

macro_rules! docs { ($($slug:literal $title:literal $group:literal),* $(,)?) => { const DOCS: &[(&str, &str, &str, &str)] = &[$(($slug, $title, $group, include_str!(concat!("../site/docs/", $slug, ".md")))),*]; } }
docs! {
    "quickstart" "Quickstart" "Start", "results" "Response format" "Start", "keys" "Authentication and limits" "Start",
    "search" "Search" "Endpoints", "landmarks" "Landmarks and businesses" "Endpoints", "suggest" "Autocomplete" "Endpoints", "reverse" "Reverse geocoding" "Endpoints", "batch" "Batch geocoding" "Endpoints", "suburbs" "Suburbs and postcodes" "Endpoints", "address" "Address by id" "Endpoints", "changes" "Change history" "Endpoints", "feedback" "Feedback" "Endpoints",
    "moving" "Migration" "Reference", "errors" "Errors" "Reference", "data" "Data and licence" "Reference", "privacy" "Logging" "Reference", "running" "Server operation" "Reference",
}
pub struct Site {
    pages: HashMap<String, String>,
}
impl Site {
    pub fn new(count: usize, landmarks: usize, release: &str) -> Self {
        let shell = include_str!("../site/shell.html");
        let millions = format!("{:.1} million", count as f64 / 1e6);
        let fill = |title: &str, class: &str, body: &str| {
            shell
                .replace("{{title}}", title)
                .replace("{{class}}", class)
                .replace("{{body}}", body)
                .replace("{{count}}", &millions)
                .replace("{{landmarks}}", &format!("{},000", landmarks / 1000))
                .replace("{{release}}", release)
        };
        let mut pages = HashMap::new();
        pages.insert(String::new(), fill("geoau: Australian address search", "home", include_str!("../site/home.html")));
        for (slug, title, _, md) in DOCS {
            let (mut nav, mut g) = (String::new(), "");
            for (s, t, group, _) in DOCS {
                if *group != g {
                    g = group;
                    nav.push_str(&format!("<h2>{g}</h2>"));
                }
                nav.push_str(&format!("<a href=\"/docs/{s}\"{}>{t}</a>", if s == slug { " aria-current=\"page\"" } else { "" }));
            }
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
            let b = b.replace("<table>", "<div class=\"wide\"><table>").replace("</table>", "</table></div>");
            let p = fill(
                &format!("{title} | geoau docs"),
                "docs",
                &format!("<nav class=\"side\" aria-label=\"Documentation\">{nav}</nav><main id=\"main\" class=\"prose\">{b}</main>"),
            );
            if *slug == "quickstart" {
                pages.insert("docs".into(), p.clone());
            }
            pages.insert(format!("docs/{slug}"), p);
        }
        Self { pages }
    }
    pub fn page(&self, p: &str) -> Response {
        let p = p.trim_end_matches('/');
        let file = |t: &'static str, b: &'static str| {
            ([(header::CONTENT_TYPE, t), (header::CACHE_CONTROL, "public, max-age=300")], b).into_response()
        };
        match p {
            "site.css" => return file("text/css; charset=utf-8", include_str!("../site/site.css")),
            "site.js" => return file("text/javascript; charset=utf-8", include_str!("../site/site.js")),
            "openapi.json" => return file("application/json", include_str!("../site/openapi.json")),
            "favicon.svg" => return file("image/svg+xml", include_str!("../site/favicon.svg")),
            _ => {}
        }
        match self.pages.get(p) {
            Some(h) => Html(h.clone()).into_response(),
            None => (StatusCode::NOT_FOUND, Html(self.pages[""].replacen("<main", "<p class=\"missing\">Page not found.</p><main", 1)))
                .into_response(),
        }
    }
}
