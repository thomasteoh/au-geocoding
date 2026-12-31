//! The administration pages, and signing in to them with OpenID Connect. Plain HTML forms, no scripts.
//!
//! Signing in uses the authorization code flow with PKCE. What has to be remembered until the provider sends the
//! browser back is in a short-lived cookie, so an unfinished sign-in costs the server nothing.
use crate::{
    api::App,
    brand,
    site::{self, esc},
    store,
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use axum::{
    Form, Router,
    extract::{Multipart, Path, Query, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post},
};
use openidconnect::{
    AdditionalClaims, AuthType, AuthorizationCode, ClientId, ClientSecret, CsrfToken, EmptyExtraTokenFields, IdTokenFields, IssuerUrl,
    Nonce, OAuth2TokenResponse, PkceCodeChallenge, PkceCodeVerifier, RedirectUrl, Scope, StandardErrorResponse, StandardTokenResponse,
    UserInfoClaims, core::*,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const HOURS: i64 = 8;

#[derive(clap::Args, Default)]
pub struct Options {
    /// The address visitors use, such as https://geoau.example.com. Needed for the administration pages
    #[arg(long, env = "GEOAU_URL")]
    url: Option<String>,
    /// The OpenID Connect provider administrators sign in with: its issuer URL
    #[arg(long, env = "GEOAU_OIDC_ISSUER")]
    oidc_issuer: Option<String>,
    #[arg(long, env = "GEOAU_OIDC_CLIENT_ID")]
    oidc_client_id: Option<String>,
    /// Not needed for a public client
    #[arg(long, env = "GEOAU_OIDC_CLIENT_SECRET", hide_env_values = true)]
    oidc_client_secret: Option<String>,
    /// A file holding the client secret, in place of the secret itself
    #[arg(long, env = "GEOAU_OIDC_CLIENT_SECRET_FILE")]
    oidc_client_secret_file: Option<PathBuf>,
    #[arg(long, env = "GEOAU_OIDC_SCOPES", default_value = "openid email profile")]
    oidc_scopes: String,
    /// Who may administer: verified email addresses or subject ids, separated by commas
    #[arg(long, env = "GEOAU_ADMINS", value_delimiter = ',')]
    admins: Vec<String>,
    /// Who may administer, by a claim the provider sends, such as groups=geoau-admins
    #[arg(long, env = "GEOAU_ADMIN_CLAIM")]
    admin_claim: Option<String>,
}
/// Checked settings, and what was last read from the provider.
pub struct Admin {
    url: String,
    issuer: IssuerUrl,
    id: String,
    secret: Option<String>,
    scopes: Vec<String>,
    admins: Vec<String>,
    claim: Option<(String, String)>,
    /// Changes with the settings that decide who gets in, which ends every session.
    mark: [u8; 32],
    provider: Mutex<Option<(Instant, CoreProviderMetadata)>>,
}
/// `None` when no provider is set.
pub fn settings(o: Options) -> Result<Option<Admin>> {
    // Compose passes an unset variable on as an empty one.
    let some = |x: Option<String>| x.map(|x| x.trim().to_string()).filter(|x| !x.is_empty());
    let Some(issuer) = some(o.oidc_issuer) else { return Ok(None) };
    let safe = |n: &str, u: &str| {
        let host = u.strip_prefix("http://").map(|x| x.split(['/', ':']).next().unwrap_or(""));
        ensure!(u.starts_with("https://") || matches!(host, Some("localhost" | "127.0.0.1")), "{n} must start with https://");
        Ok(())
    };
    let url = some(o.url).context("GEOAU_URL is needed with GEOAU_OIDC_ISSUER")?.trim_end_matches('/').to_string();
    safe("GEOAU_URL", &url)?;
    ensure!(url.matches('/').count() == 2, "GEOAU_URL must have no path");
    safe("GEOAU_OIDC_ISSUER", &issuer)?;
    let id = some(o.oidc_client_id).context("GEOAU_OIDC_CLIENT_ID is needed with GEOAU_OIDC_ISSUER")?;
    let file = o.oidc_client_secret_file.filter(|p| !p.as_os_str().is_empty());
    let file = file.map(|p| std::fs::read_to_string(&p).with_context(|| format!("reading {}", p.display()))).transpose()?;
    let claim = match some(o.admin_claim) {
        Some(c) => {
            let (k, v) = c
                .split_once('=')
                .filter(|x| !x.0.is_empty() && !x.1.is_empty())
                .context("GEOAU_ADMIN_CLAIM must look like groups=geoau-admins")?;
            Some((k.to_string(), v.to_string()))
        }
        None => None,
    };
    let admins: Vec<_> = o.admins.iter().map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
    ensure!(claim.is_some() || !admins.is_empty(), "GEOAU_ADMINS or GEOAU_ADMIN_CLAIM must say who may administer");
    let mark = Sha256::digest(serde_json::to_vec(&(&issuer, &id, &admins, &claim))?).into();
    Ok(Some(Admin {
        url,
        issuer: IssuerUrl::new(issuer)?,
        id,
        secret: some(file).or(some(o.oidc_client_secret)),
        scopes: o.oidc_scopes.split_whitespace().filter(|s| *s != "openid").map(Into::into).collect(),
        admins,
        claim,
        mark,
        provider: Mutex::default(),
    }))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Extra(HashMap<String, Value>);
impl AdditionalClaims for Extra {}
type Fields = IdTokenFields<Extra, EmptyExtraTokenFields, CoreGenderClaim, CoreJweContentEncryptionAlgorithm, CoreJwsSigningAlgorithm>;
type Client = openidconnect::Client<
    Extra,
    CoreAuthDisplay,
    CoreGenderClaim,
    CoreJweContentEncryptionAlgorithm,
    CoreJsonWebKey,
    CoreAuthPrompt,
    StandardErrorResponse<CoreErrorResponseType>,
    StandardTokenResponse<Fields, CoreTokenType>,
    CoreTokenIntrospectionResponse,
    CoreRevocableToken,
    CoreRevocationErrorResponse,
    openidconnect::EndpointSet,
    openidconnect::EndpointNotSet,
    openidconnect::EndpointNotSet,
    openidconnect::EndpointNotSet,
    openidconnect::EndpointMaybeSet,
    openidconnect::EndpointMaybeSet,
>;
/// Calls the provider. Redirects are not followed, so it can't send the server elsewhere.
fn call(r: openidconnect::HttpRequest) -> Result<openidconnect::HttpResponse, std::io::Error> {
    let a: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .max_redirects(0)
        .max_redirects_will_error(false)
        .http_status_as_error(false)
        .user_agent(concat!("geoau/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let (head, mut body) = a.run(r).map_err(std::io::Error::other)?.into_parts();
    let b = body.with_config().limit(1 << 20).read_to_vec().map_err(std::io::Error::other)?;
    Ok(openidconnect::http::Response::from_parts(head, b))
}
/// Who signed in, as the provider describes them.
struct Who {
    sub: String,
    name: String,
    allowed: bool,
}
impl Admin {
    fn client(&self) -> Result<Client> {
        let mut p = self.provider.lock().unwrap();
        if p.as_ref().is_none_or(|x| x.0.elapsed() > Duration::from_secs(300)) {
            *p = Some((Instant::now(), CoreProviderMetadata::discover(&self.issuer, &call).map_err(why)?));
        }
        let m = p.as_ref().unwrap().1.clone();
        // Basic is the default of the standard, for a provider that doesn't say.
        let basic = m.token_endpoint_auth_methods_supported().is_none_or(|v| v.contains(&CoreClientAuthMethod::ClientSecretBasic));
        Ok(Client::from_provider_metadata(m, ClientId::new(self.id.clone()), self.secret.clone().map(ClientSecret::new))
            .set_auth_type(if basic { AuthType::BasicAuth } else { AuthType::RequestBody })
            .set_redirect_uri(RedirectUrl::new(format!("{}/admin/callback", self.url))?))
    }
    /// Where to send the browser, and what to keep until it is back.
    fn begin(&self) -> Result<(String, String)> {
        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
        let c = self.client()?;
        let mut r = c
            .authorize_url(CoreAuthenticationFlow::AuthorizationCode, CsrfToken::new_random, Nonce::new_random)
            .set_pkce_challenge(challenge);
        for s in &self.scopes {
            r = r.add_scope(Scope::new(s.clone()));
        }
        let (u, state, nonce) = r.url();
        Ok((u.into(), format!("{}.{}.{}", state.secret(), nonce.secret(), verifier.secret())))
    }
    fn finish(&self, code: String, nonce: String, verifier: String) -> Result<Who> {
        use CoreJwsSigningAlgorithm::*;
        let c = self.client()?;
        let t = c
            .exchange_code(AuthorizationCode::new(code))?
            .set_pkce_verifier(PkceCodeVerifier::new(verifier))
            .request(&call)
            .map_err(why)?;
        let id = t.extra_fields().id_token().context("the provider sent no ID token")?;
        // Only signatures made with the provider's own key. Other audiences are fine if the token was issued to geoau.
        let check = c
            .id_token_verifier()
            .set_allowed_algs([
                RsaSsaPkcs1V15Sha256,
                RsaSsaPkcs1V15Sha384,
                RsaSsaPkcs1V15Sha512,
                RsaSsaPssSha256,
                RsaSsaPssSha384,
                RsaSsaPssSha512,
                EcdsaP256Sha256,
                EcdsaP384Sha384,
                EdDsa,
            ])
            .set_other_audience_verifier_fn(|_| true);
        let x = id.claims(&check, &Nonce::new(nonce)).map_err(why)?;
        ensure!(x.authorized_party().is_none_or(|p| p.as_str() == self.id), "the ID token was issued to another client");
        let mut said = vec![serde_json::to_value(x)?];
        // Some providers send only the subject in the ID token. The library checks that both name the same person.
        if let Ok(r) = c.user_info(t.access_token().clone(), Some(x.subject().clone())) {
            match r
                .request::<Extra, CoreGenderClaim, _>(&call)
                .map_err(why)
                .and_then(|u: UserInfoClaims<_, _>| Ok(serde_json::to_value(u)?))
            {
                Ok(u) => said.push(u),
                Err(e) => tracing::warn!("sign-in: the provider's user details were not used: {e:#}"),
            }
        }
        let sub = x.subject().to_string();
        let name = ["email", "preferred_username", "name"]
            .iter()
            .find_map(|k| said.iter().find_map(|c| c[k].as_str()))
            .unwrap_or(&sub)
            .to_string();
        Ok(Who { allowed: self.allows(&sub, &said), sub, name })
    }
    /// An address counts only if the provider says it was verified, as some let people type in any.
    fn allows(&self, sub: &str, said: &[Value]) -> bool {
        let verified = |c: &Value| c["email_verified"] == true || c["email_verified"] == "true";
        let listed =
            |x: &String| x == sub || said.iter().any(|c| verified(c) && c["email"].as_str().is_some_and(|e| e.eq_ignore_ascii_case(x)));
        let has = |v: &Value, want: &str| match v {
            Value::Array(a) => a.iter().any(|x| x == want),
            v => v == want,
        };
        self.admins.iter().any(listed) || self.claim.as_ref().is_some_and(|(k, w)| said.iter().any(|c| has(&c[k], w)))
    }
    fn cookie(&self, name: &str, value: &str, secs: i64) -> HeaderValue {
        let secure = if self.url.starts_with("https") { "; Secure" } else { "" };
        HeaderValue::from_str(&format!("{}={value}; Path=/; HttpOnly; SameSite=Lax; Max-Age={secs}{secure}", self.cookie_name(name)))
            .unwrap()
    }
    /// The prefix makes browsers refuse a cookie of this name from a sibling domain.
    fn cookie_name(&self, name: &str) -> String {
        format!("{}geoau_{name}", if self.url.starts_with("https") { "__Host-" } else { "" })
    }
    fn read(&self, h: &HeaderMap, name: &str) -> Option<String> {
        let n = self.cookie_name(name);
        let all = h.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok());
        all.flat_map(|v| v.split(';')).filter_map(|c| c.trim().split_once('=')).find(|c| c.0 == n).map(|c| c.1.to_string())
    }
}
/// The whole chain of causes, which the library's own messages leave out.
fn why(e: impl std::error::Error) -> anyhow::Error {
    let (mut s, mut at) = (e.to_string(), e.source());
    while let Some(x) = at {
        s = format!("{s}: {x}");
        at = x.source();
    }
    anyhow!(s)
}

pub fn tables(c: &Connection) -> Result<()> {
    Ok(c.execute_batch(
        "CREATE TABLE IF NOT EXISTS session(hash BLOB PRIMARY KEY, name TEXT NOT NULL, mark BLOB NOT NULL, ends INTEGER NOT NULL) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS activity(id INTEGER PRIMARY KEY, at TEXT NOT NULL DEFAULT (datetime('now')), who TEXT NOT NULL, what TEXT NOT NULL);",
    )?)
}
fn log(c: &Connection, who: &str, what: &str) -> Result<()> {
    tracing::info!("admin: {who}: {what}");
    c.execute("INSERT INTO activity(who,what) VALUES(?,?)", [who, what])?;
    Ok(())
}
fn hash(parts: &[&str]) -> [u8; 32] {
    Sha256::digest(parts.join("\0")).into()
}
/// A signed-in administrator, and the proof that a form came from their own page.
#[derive(Clone)]
struct Me {
    name: String,
    token: String,
    form: String,
}
type S = State<Arc<App>>;
type R = Result<Response, Bad>;
struct Bad(StatusCode, String);
impl From<anyhow::Error> for Bad {
    fn from(e: anyhow::Error) -> Self {
        tracing::error!("admin: {e:#}");
        Bad(StatusCode::INTERNAL_SERVER_ERROR, "This page failed. The failure was logged.".into())
    }
}
impl IntoResponse for Bad {
    fn into_response(self) -> Response {
        (self.0, Html(shell(None, "Administration", &format!("<p>{}</p><p><a href=\"/admin\">Administration</a></p>", esc(&self.1)), None)))
            .into_response()
    }
}
async fn db<T: Send + 'static>(a: &Arc<App>, f: impl FnOnce(&Connection) -> Result<T> + Send + 'static) -> Result<T> {
    let p = a.s.path.clone();
    tokio::task::spawn_blocking(move || f(&store::open(&p)?)).await?
}
fn conf(a: &App) -> &Arc<Admin> {
    a.set.admin.as_ref().expect("the pages are only served when this is set")
}

const TABS: [(&str, &str, &str); 9] = [
    ("", "/admin", "Overview"),
    ("Access", "/admin/keys", "API keys"),
    ("Monitoring", "/admin/usage", "Usage"),
    ("Monitoring", "/admin/searches", "Difficult searches"),
    ("Monitoring", "/admin/feedback", "Feedback"),
    ("Monitoring", "/admin/activity", "Activity"),
    ("Settings", "/admin/appearance", "Appearance"),
    ("Manuals", "/admin/docs/running", "Server operation"),
    ("Manuals", "/admin/docs/admin", "Administration"),
];
fn shell(s: Option<&site::Site>, title: &str, body: &str, me: Option<(&Me, &str)>) -> String {
    let (mark, icon, css) = s.map_or(("<a class=\"brand\" href=\"/\">Home</a>".into(), "/favicon.svg".into(), String::new()), |s| {
        (site::mark(&s.brand), site::icon(&s.brand), brand::tag(s.css.as_bytes()))
    });
    let name = s.map_or(String::new(), |s| format!(" | {}", esc(&s.brand.name)));
    let alone = if me.is_none() { " alone" } else { "" };
    let (nav, out) = me.map_or_else(Default::default, |(m, at)| {
        let out = format!(
            "<form class=\"out\" method=\"post\" action=\"/admin/logout\">{}<span>{}</span><button>Sign out</button></form>",
            m.field(),
            esc(&m.name)
        );
        (site::menu("Administration", at, TABS.iter().map(|t| (t.0, t.1.to_string(), t.2))), out)
    });
    // A manual starts with its own heading.
    let h1 = if body.starts_with("<h1>") { String::new() } else { format!("<h1>{title}</h1>") };
    format!(
        "<!doctype html><html lang=\"en-AU\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><meta name=\"robots\" content=\"noindex\"><title>{title}{name}</title><link rel=\"icon\" href=\"{icon}\"><link rel=\"stylesheet\" href=\"/site.css?{css}\"></head><body class=\"docs admin{alone}\"><a class=\"skip\" href=\"#main\">Skip to content</a><header class=\"top\"><div class=\"where\">{mark}<a href=\"/admin\">Administration</a></div><nav aria-label=\"Main\"><a href=\"/\">Search</a><a href=\"/docs\">API docs</a></nav>{out}</header>{nav}<main id=\"main\" class=\"prose\">{h1}{body}</main></body></html>"
    )
}
impl Me {
    fn field(&self) -> String {
        format!("<input type=\"hidden\" name=\"form\" value=\"{}\">", self.form)
    }
    fn page(&self, a: &App, at: &str, body: &str) -> Response {
        let title = TABS.iter().find(|t| t.1 == at).map_or("Administration", |t| t.2);
        Html(shell(Some(&a.site()), title, body, Some((self, at)))).into_response()
    }
}
/// A table of the rows a query gives.
fn table(c: &Connection, heads: &[&str], none: &str, sql: &str) -> Result<String> {
    let mut q = c.prepare(sql)?;
    let n = heads.len();
    let rows = q.query_map([], |r| {
        (0..n)
            .map(|i| {
                Ok(match r.get_ref(i)? {
                    rusqlite::types::ValueRef::Integer(x) => format!("<td class=\"n\">{x}</td>"),
                    v => format!("<td>{}</td>", esc(&String::from_utf8_lossy(v.as_bytes_or_null()?.unwrap_or_default()))),
                })
            })
            .collect::<rusqlite::Result<String>>()
    })?;
    let rows = rows.map(|r| Ok(format!("<tr>{}</tr>", r?))).collect::<Result<String>>()?;
    if rows.is_empty() {
        return Ok(format!("<p>{none}</p>"));
    }
    let heads: String = heads.iter().map(|h| format!("<th>{h}</th>")).collect();
    Ok(format!("<div class=\"wide\"><table><tr>{heads}</tr>{rows}</table></div>"))
}

/// Lets administrators through. Others get the sign-in page, whatever they asked for.
async fn guard(State(a): S, mut r: Request, next: Next) -> Response {
    let c = conf(&a);
    let me = match c.read(r.headers(), "session") {
        Some(t) => {
            let (h, mark) = (hash(&[&t]), c.mark);
            let name = db(&a, move |d| {
                Ok(d.query_row("SELECT name FROM session WHERE hash=? AND mark=? AND ends>unixepoch()", params![h, mark], |r| {
                    r.get::<_, String>(0)
                })
                .optional()?)
            });
            match name.await {
                Ok(n) => n.map(|name| Me { name, form: hex(&hash(&["form", &t])), token: t }),
                Err(e) => return Bad::from(e).into_response(),
            }
        }
        None => None,
    };
    let Some(me) = me else {
        let b = "<p>Access is limited to administrators.</p><p><a class=\"button\" href=\"/admin/login\">Sign in</a></p>";
        return (StatusCode::UNAUTHORIZED, Html(shell(Some(&a.site()), "Administration", b, None))).into_response();
    };
    r.extensions_mut().insert(me);
    next.run(r).await
}
fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
type I = axum::Extension<Me>;
#[derive(Deserialize)]
struct Post {
    form: String,
    #[serde(default)]
    name: String,
}
impl Post {
    fn check(&self, me: &Me) -> Result<(), Bad> {
        // Hashes of a random secret, so a comparison that stops early tells nothing useful.
        if hash(&[&self.form]) == hash(&[&me.form]) {
            Ok(())
        } else {
            Err(Bad(StatusCode::FORBIDDEN, "This form is out of date. Load the page again.".into()))
        }
    }
}

async fn login(State(a): S) -> R {
    let c = conf(&a).clone();
    let r = {
        let c = c.clone();
        tokio::task::spawn_blocking(move || c.begin()).await.map_err(anyhow::Error::from)?
    };
    match r {
        Ok((to, keep)) => Ok(([(header::SET_COOKIE, c.cookie("login", &keep, 600))], Redirect::to(&to)).into_response()),
        Err(e) => {
            tracing::error!("sign-in: {e:#}");
            Err(Bad(
                StatusCode::BAD_GATEWAY,
                "The sign-in provider can't be reached, or its settings are wrong. The reason was logged.".into(),
            ))
        }
    }
}
async fn callback(State(a): S, h: HeaderMap, Query(q): Query<HashMap<String, String>>) -> R {
    let c = conf(&a).clone();
    let gone = c.cookie("login", "", 0);
    let fail = |code, why: &str| {
        Ok((code, [(header::SET_COOKIE, gone.clone())], Html(shell(Some(&a.site()), "Sign-in failed", why, None))).into_response())
    };
    let again = "<p><a class=\"button\" href=\"/admin/login\">Try again</a></p>";
    let keep = c.read(&h, "login").unwrap_or_default();
    let parts: Vec<_> = keep.split('.').map(String::from).collect();
    let ([state, nonce, verifier], Some(back)) = (&parts[..], q.get("state")) else {
        return fail(StatusCode::BAD_REQUEST, &format!("<p>The sign-in took too long, or was started in another browser.</p>{again}"));
    };
    if state.is_empty() || hash(&[state]) != hash(&[back]) {
        return fail(StatusCode::BAD_REQUEST, &format!("<p>The sign-in took too long, or was started in another browser.</p>{again}"));
    }
    let Some(code) = q.get("code").cloned() else {
        let e = q.get("error").map_or("no reason given", String::as_str);
        return fail(StatusCode::FORBIDDEN, &format!("<p>The provider refused the sign-in: {}.</p>{again}", esc(e)));
    };
    let (nonce, verifier) = (nonce.clone(), verifier.clone());
    let who = {
        let c = c.clone();
        tokio::task::spawn_blocking(move || c.finish(code, nonce, verifier)).await.map_err(anyhow::Error::from)?
    };
    let who = match who {
        Ok(w) => w,
        Err(e) => {
            tracing::error!("sign-in: {e:#}");
            return fail(
                StatusCode::BAD_GATEWAY,
                &format!("<p>The provider's answer could not be verified. The reason was logged.</p>{again}"),
            );
        }
    };
    if !who.allowed {
        tracing::warn!("sign-in: {} (subject {}) is not an administrator", who.name, who.sub);
        let b = format!("<p>{} is not an administrator. Subject id: <code>{}</code></p>{again}", esc(&who.name), esc(&who.sub));
        return fail(StatusCode::FORBIDDEN, &b);
    }
    let token = store::random()?;
    let (k, mark) = (hash(&[&token]), c.mark);
    db(&a, move |d| {
        d.execute("DELETE FROM session WHERE ends<=unixepoch()", [])?;
        d.execute("INSERT INTO session VALUES(?,?,?,unixepoch()+?)", params![k, who.name, mark, HOURS * 3600])?;
        log(d, &who.name, "Signed in")
    })
    .await?;
    let mut r = Redirect::to("/admin").into_response();
    r.headers_mut().append(header::SET_COOKIE, gone);
    r.headers_mut().append(header::SET_COOKIE, c.cookie("session", &token, HOURS * 3600));
    Ok(r)
}
async fn logout(State(a): S, me: I, Form(p): Form<Post>) -> R {
    p.check(&me)?;
    let k = hash(&[&me.token]);
    db(&a, move |d| Ok(d.execute("DELETE FROM session WHERE hash=?", [k])?)).await?;
    Ok((
        [(header::SET_COOKIE, conf(&a).cookie("session", "", 0))],
        Html(shell(Some(&a.site()), "Signed out", "<p><a class=\"button\" href=\"/admin/login\">Sign in</a></p>", None)),
    )
        .into_response())
}

/// The state of the server, and what may need attention.
async fn overview(State(a): S, me: I) -> R {
    let [keys, week, hard, feedback] = db(&a, |d| {
        let n = |q: &str| d.query_row(q, [], |r| r.get::<_, i64>(0));
        Ok([
            n("SELECT count(*) FROM key WHERE revoked IS NULL")?,
            n("SELECT coalesce(sum(n),0) FROM count WHERE day>date('now','-7 days')")?,
            n("SELECT count(*) FROM hard WHERE last>date('now','-7 days')")?,
            n("SELECT count(*) FROM feedback WHERE day>date('now','-7 days')")?,
        ])
    })
    .await?;
    let card = |to: &str, n: i64, one: &str, many: &str, note: &str| {
        format!("<a href=\"{to}\"><b>{}</b>{}<small>{note}</small></a>", commas(n), if n == 1 { one } else { many })
    };
    let cards = [
        card("/admin/keys", keys, "active API key", "active API keys", "Create or revoke"),
        card("/admin/usage", week, "request", "requests", "Last 7 days"),
        card("/admin/searches", hard, "difficult search", "difficult searches", "Last 7 days"),
        card("/admin/feedback", feedback, "feedback report", "feedback reports", "Last 7 days"),
    ]
    .concat();
    let faults = a.troubles();
    let state = if faults.is_empty() {
        "<p class=\"state exact\">No faults.</p>".into()
    } else {
        faults.iter().map(|f| format!("<p class=\"state low\" role=\"alert\">{}</p>", esc(f))).collect::<String>()
    };
    let places = a.e.places.as_ref();
    let rows = [
        ("Version", env!("CARGO_PKG_VERSION").to_string()),
        ("Address data", format!("{}, {} addresses", esc(a.e.d.meta.get(0)), commas(a.e.current as i64))),
        (
            "Landmark data",
            places.map_or("Not loaded".into(), |p| format!("Map of {}, {} landmarks", esc(p.meta.get(0)), commas(p.spots.len() as i64))),
        ),
        ("Landmark updates", if a.set.refresh_days == 0 { "Off".into() } else { format!("Every {} days", a.set.refresh_days) }),
        (
            "Backups",
            a.set.backup_dir.as_ref().map_or("Off".into(), |p| format!("Daily, to <code>{}</code>", esc(&p.display().to_string()))),
        ),
        ("API access", if a.set.open { "Open, with a rate limit" } else { "Key required" }.into()),
    ]
    .map(|(k, v)| format!("<tr><th scope=\"row\">{k}</th><td>{v}</td></tr>"))
    .concat();
    let b = format!(
        "{state}<div class=\"cards\">{cards}</div><h2>Server</h2><div class=\"wide\"><table>{rows}</table></div><p><a href=\"/admin/docs/running\">Server operation</a> describes updates, backups and settings.</p>"
    );
    Ok(me.page(&a, "/admin", &b))
}
fn commas(n: i64) -> String {
    let s = n.to_string();
    s.bytes()
        .enumerate()
        .map(|(i, c)| if i > 0 && (s.len() - i).is_multiple_of(3) { format!(",{}", c as char) } else { (c as char).to_string() })
        .collect()
}
async fn manual(State(a): S, me: I, Path(slug): Path<String>) -> R {
    let b = site::manual(&slug, &conf(&a).url).ok_or(Bad(StatusCode::NOT_FOUND, "Page not found.".into()))?;
    Ok(me.page(&a, &format!("/admin/docs/{slug}"), &b))
}

async fn keys(State(a): S, me: I) -> R {
    keys_page(&a, me.0, String::new()).await
}
async fn keys_page(a: &Arc<App>, me: Me, top: String) -> R {
    let m = me.clone();
    let rows = db(a, move |d| {
        let mut q = d.prepare("SELECT name,created,revoked FROM key ORDER BY revoked IS NOT NULL,created DESC,name")?;
        let r = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?)))?;
        let mut o = String::new();
        for x in r {
            let (name, made, gone) = x?;
            let name = esc(&name);
            let last = match gone {
                Some(d) => format!("Revoked {d}"),
                None => format!("<form method=\"post\" action=\"/admin/keys/revoke\">{}<input type=\"hidden\" name=\"name\" value=\"{name}\"><button aria-label=\"Revoke {name}\">Revoke</button></form>", m.field()),
            };
            o.push_str(&format!("<tr><td>{name}</td><td>{made}</td><td>{last}</td></tr>"));
        }
        Ok(o)
    })
    .await?;
    let list = if rows.is_empty() {
        "<p>No keys.</p>".into()
    } else {
        format!("<div class=\"wide\"><table><tr><th>Name</th><th>Created</th><th>Status</th></tr>{rows}</table></div>")
    };
    let b = format!(
        "{top}<form class=\"add\" method=\"post\" action=\"/admin/keys\">{}<label for=\"name\">Name of the application</label><div><input id=\"name\" name=\"name\" required maxlength=\"100\" autocomplete=\"off\"><button class=\"go\">Create key</button></div></form>{list}",
        me.field()
    );
    Ok(me.page(a, "/admin/keys", &b))
}
async fn add(State(a): S, me: I, Form(p): Form<Post>) -> R {
    p.check(&me)?;
    let (name, who) = (p.name.trim().to_string(), me.name.clone());
    if name.is_empty() || name.chars().count() > 100 || name.chars().any(char::is_control) {
        return keys_page(&a, me.0, "<p class=\"low\">A name of up to 100 characters is needed.</p>".into()).await;
    }
    let shown = esc(&name);
    let k = db(&a, move |d| {
        if d.query_row("SELECT 1 FROM key WHERE name=?", [&name], |_| Ok(())).optional()?.is_some() {
            return Ok(None);
        }
        let k = store::add_key(d, &name)?;
        log(d, &who, &format!("Created key: {name}"))?;
        Ok(Some(k))
    })
    .await?;
    let top = match k {
        Some(k) => {
            a.reload()?;
            format!("<div class=\"made\" role=\"status\"><p>Key for {shown}. It is not shown again.</p><pre><code>{k}</code></pre></div>")
        }
        None => format!("<p class=\"low\">There is already a key named {shown}.</p>"),
    };
    keys_page(&a, me.0, top).await
}
async fn revoke(State(a): S, me: I, Form(p): Form<Post>) -> R {
    p.check(&me)?;
    let who = me.name.clone();
    db(&a, move |d| {
        if store::revoke(d, &p.name)? {
            log(d, &who, &format!("Revoked key: {}", p.name))?;
        }
        Ok(())
    })
    .await?;
    a.reload()?;
    Ok(Redirect::to("/admin/keys").into_response())
}
async fn look(State(a): S, me: I) -> Response {
    look_page(&a, &me, "")
}
fn look_page(a: &App, me: &Me, top: &str) -> Response {
    let site = a.site();
    let b = &site.brand;
    let image = |key: &str, title: &str, hint: &str, i: &Option<brand::Image>| {
        let now = i.as_ref().map_or(String::new(), |i| {
            format!("<div class=\"now\"><img src=\"/{key}?{}\" alt=\"Current image\"><label><input type=\"checkbox\" name=\"no_{key}\" value=\"1\"> Remove</label></div>", i.tag)
        });
        format!(
            "<label for=\"{key}\">{title}</label><small>{hint}</small>{now}<input type=\"file\" id=\"{key}\" name=\"{key}\" accept=\".svg,.png,.webp,.jpg,.jpeg\">"
        )
    };
    let body = format!(
        "{top}<form class=\"look\" method=\"post\" enctype=\"multipart/form-data\">{}\
        <label for=\"name\">Name</label><small>Shown in page titles, and at the top of each page if there is no logo.</small><input id=\"name\" name=\"name\" maxlength=\"60\" required value=\"{}\">\
        <label for=\"colour\">Accent colour</label><small>Used for links and buttons. The shade is adjusted where text would be hard to read.</small><div class=\"pick\"><input type=\"color\" id=\"colour\" name=\"colour\" value=\"{}\"> <label><input type=\"checkbox\" name=\"no_colour\" value=\"1\"{}> Use the default colours</label></div>\
        <label for=\"contact\">Contact link</label><small>Shown at the top of each page. A web address, or an email address as mailto:maps@example.com.</small><input id=\"contact\" name=\"contact\" maxlength=\"300\" value=\"{}\">\
        {}{}<button class=\"go\">Save</button></form>",
        me.field(),
        esc(&b.name),
        esc(b.colour.as_deref().unwrap_or("#00573f")),
        if b.colour.is_none() { " checked" } else { "" },
        esc(b.contact.as_deref().unwrap_or("")),
        image("logo", "Logo", "SVG, PNG, WebP or JPEG, up to 256 KB. It should be readable on light and dark backgrounds.", &b.logo),
        image("icon", "Browser tab icon", "A square image in the same formats.", &b.icon),
    );
    me.page(a, "/admin/appearance", &body)
}
async fn restyle(State(a): S, me: I, mut m: Multipart) -> R {
    let mut got = HashMap::<String, Vec<u8>>::new();
    let odd =
        |e: axum::extract::multipart::MultipartError| Bad(e.status(), "The form could not be read. The images may be too large.".into());
    while let Some(f) = m.next_field().await.map_err(odd)? {
        let n = f.name().unwrap_or("").to_string();
        got.insert(n, f.bytes().await.map_err(odd)?.into());
    }
    let text = |k: &str| got.get(k).map(|b| String::from_utf8_lossy(b).to_string()).unwrap_or_default();
    Post { form: text("form"), name: String::new() }.check(&me)?;
    let who = me.name.clone();
    let wrong = db(&a, move |d| {
        let t = d.unchecked_transaction()?;
        for k in ["name", "colour", "contact", "logo", "icon"] {
            let image = ["logo", "icon"].contains(&k);
            let v = if got.contains_key(&format!("no_{k}")) { &[][..] } else { got.get(k).map_or(&[][..], |v| v) };
            // No file chosen means no change.
            if image && v.is_empty() && !got.contains_key(&format!("no_{k}")) {
                continue;
            }
            if let Err(e) = brand::set(&t, k, v) {
                return Ok(Some(e.to_string()));
            }
        }
        log(&t, &who, "Changed the appearance")?;
        t.commit()?;
        Ok(None)
    })
    .await?;
    a.reload()?;
    let top = wrong
        .map_or("<p role=\"status\">Saved.</p>".into(), |w| format!("<p class=\"low\" role=\"alert\">{} Nothing was saved.</p>", esc(&w)));
    Ok(look_page(&a, &me, &top))
}
/// The pages that only show a table.
async fn show(State(a): S, me: I, r: Request) -> R {
    let at = r.uri().path().trim_end_matches('/').to_string();
    let page = at.clone();
    let b = db(&a, move |d| match page.as_str() {
        "/admin/usage" => Ok(format!(
            "<h2>Last 30 days</h2>{}<h2>By day</h2>{}",
            table(
                d,
                &["Endpoint", "Result", "Requests"],
                "No requests.",
                "SELECT endpoint,outcome,sum(n) FROM count WHERE day>date('now','-30 days') GROUP BY 1,2 ORDER BY 3 DESC"
            )?,
            table(
                d,
                &["Day", "Requests"],
                "No requests.",
                "SELECT day,sum(n) FROM count WHERE day>date('now','-30 days') GROUP BY 1 ORDER BY 1 DESC"
            )?
        )),
        "/admin/searches" => Ok(format!(
            "<p>The 200 most frequent searches without a confident result. Searches are deleted 90 days after they were last made.</p>{}",
            table(
                d,
                &["Search", "Result", "Best answer", "Count", "Last"],
                "None recorded.",
                "SELECT query,reason,answer,n,last FROM hard ORDER BY n DESC,last DESC LIMIT 200"
            )?
        )),
        "/admin/feedback" => table(
            d,
            &["Day", "Search", "Expected", "Comment"],
            "None received.",
            "SELECT day,query,expected,comment FROM feedback ORDER BY id DESC LIMIT 200",
        ),
        "/admin/activity" => Ok(format!(
            "<p>The last 200 sign-ins and changes, in UTC. Changes made on the command line are not included.</p>{}",
            table(
                d,
                &["Time", "Administrator", "Action"],
                "None recorded.",
                "SELECT at,who,what FROM activity ORDER BY id DESC LIMIT 200"
            )?
        )),
        _ => bail!("no page {page}"),
    })
    .await?;
    Ok(me.page(&a, &at, &b))
}

/// `None` when no provider is set: then there are no such pages.
pub fn router(a: &Arc<App>) -> Option<Router<Arc<App>>> {
    a.set.admin.as_ref()?;
    let inside = Router::new()
        .route("/admin", get(overview))
        .route("/admin/docs/{slug}", get(manual))
        .route("/admin/keys", get(keys).post(add))
        .route("/admin/keys/revoke", post(revoke))
        .route("/admin/usage", get(show))
        .route("/admin/searches", get(show))
        .route("/admin/feedback", get(show))
        .route("/admin/activity", get(show))
        .route("/admin/appearance", get(look).post(restyle))
        .route("/admin/logout", post(logout))
        .layer(middleware::from_fn_with_state(a.clone(), guard));
    Some(inside.route("/admin/login", get(login)).route("/admin/callback", get(callback)).layer(middleware::map_response(
        |mut r: Response| async {
            let h = r.headers_mut();
            h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
            h.insert(
                header::CONTENT_SECURITY_POLICY,
                HeaderValue::from_static(
                    "default-src 'none'; style-src 'self'; img-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'",
                ),
            );
            r
        },
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn set(admins: &[&str], claim: Option<&str>) -> Admin {
        settings(Options {
            url: Some("https://geo.example/".into()),
            oidc_issuer: Some("https://id.example".into()),
            oidc_client_id: Some("geoau".into()),
            admins: admins.iter().map(|x| x.to_string()).collect(),
            admin_claim: claim.map(Into::into),
            ..Default::default()
        })
        .unwrap()
        .unwrap()
    }
    #[test]
    fn who_gets_in() {
        let a = set(&["Ann@Example.com", "id-7"], Some("groups=geo"));
        let ok = |sub: &str, c: Value| a.allows(sub, &[c]);
        assert!(ok("1", json!({"email": "ann@example.com", "email_verified": true})));
        assert!(!ok("1", json!({"email": "ann@example.com", "email_verified": false})));
        assert!(!ok("1", json!({"email": "ann@example.com"})));
        assert!(!ok("1", json!({"name": "id-7", "preferred_username": "ann@example.com"})));
        assert!(ok("id-7", json!({})));
        assert!(ok("1", json!({"groups": ["x", "geo"]})));
        assert!(ok("1", json!({"groups": "geo"})));
        assert!(!ok("1", json!({"groups": ["geography", "GEO"]})));
        assert!(!ok("1", json!({"roles": ["geo"]})));
        // One part of an answer can't vouch for an address in another.
        assert!(!a.allows("1", &[json!({"email_verified": true}), json!({"email": "ann@example.com"})]));
    }
    #[test]
    fn settings_must_make_sense() {
        let o = |url: &str, issuer: &str, admins: &str| {
            settings(Options {
                url: Some(url.into()),
                oidc_issuer: Some(issuer.into()),
                oidc_client_id: Some("x".into()),
                admins: vec![admins.into()],
                ..Default::default()
            })
        };
        assert!(settings(Options::default()).unwrap().is_none());
        assert!(o("", "", "").unwrap().is_none());
        assert!(o("https://a", "https://b", "me").is_ok());
        assert!(o("http://localhost:8080", "http://127.0.0.1:5556/dex", "me").is_ok());
        for (u, i, a) in [
            ("https://a", "https://b", ""),
            ("", "https://b", "me"),
            ("http://a", "https://b", "me"),
            ("https://a", "http://b", "me"),
            ("https://a/x", "https://b", "me"),
            ("https://a", "http://localhost.evil", "me"),
        ] {
            assert!(o(u, i, a).is_err(), "{u} {i} {a}");
        }
        assert_ne!(set(&["a"], None).mark, set(&["b"], None).mark);
    }
}
