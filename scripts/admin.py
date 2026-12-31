#!/usr/bin/env python3
"""Tests signing in, the administration pages and branding, with a sign-in provider of its own that can also cheat.

Starts a server on ports 18111 and 18112, with new keys, on existing data. Needs the cryptography package.
    scripts/admin.py GEOAU_PROGRAM DATA_FOLDER
"""
import base64, hashlib, http.cookiejar, http.server, json, os, re, subprocess, sys, tempfile, threading, time, urllib.error, urllib.parse, urllib.request
from cryptography.hazmat.primitives import hashes
from cryptography.hazmat.primitives.asymmetric import padding, rsa
GEOAU, DATA = sys.argv[1:3]; APP, IDP = "http://127.0.0.1:18111", "http://127.0.0.1:18112"
b64 = lambda b: base64.urlsafe_b64encode(b if isinstance(b, bytes) else json.dumps(b).encode()).rstrip(b"=").decode()
RIGHT, WRONG = (rsa.generate_private_key(public_exponent=65537, key_size=2048) for _ in range(2))
num = lambda n: b64(n.to_bytes((n.bit_length() + 7) // 8, "big"))
way = {}; codes = {}; fails = 0  # way: how the provider behaves

def token(claims):
    alg = way.get("alg", "RS256"); body = b64({"alg": alg, "kid": "k", "typ": "JWT"}) + "." + b64(claims)
    if alg == "none": return body + "."
    if alg == "HS256":
        import hmac
        return body + "." + b64(hmac.new(b"secret", body.encode(), hashlib.sha256).digest())
    return body + "." + b64((WRONG if way.get("forge") else RIGHT).sign(body.encode(), padding.PKCS1v15(), hashes.SHA256()))

class Provider(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def give(self, o, code=200):
        self.send_response(code); self.send_header("content-type", "application/json"); self.end_headers(); self.wfile.write(json.dumps(o).encode())
    def do_GET(self):
        u = urllib.parse.urlsplit(self.path); q = dict(urllib.parse.parse_qsl(u.query))
        if u.path.endswith("openid-configuration"):
            return self.give({"issuer": IDP, "authorization_endpoint": IDP + "/auth", "token_endpoint": IDP + "/token", "jwks_uri": IDP + "/keys", "userinfo_endpoint": IDP + "/me", "response_types_supported": ["code"], "subject_types_supported": ["public"], "id_token_signing_alg_values_supported": ["RS256", "HS256", "none"]})
        if u.path == "/keys":
            n = RIGHT.public_key().public_numbers(); return self.give({"keys": [{"kty": "RSA", "use": "sig", "alg": "RS256", "kid": "k", "n": num(n.n), "e": num(n.e)}]})
        if u.path == "/me":
            return self.give({"sub": way.get("me_sub", "s1"), **way.get("me", {})})
        if u.path == "/auth":
            assert q["code_challenge_method"] == "S256" and "openid" in q["scope"].split()
            code = b64(os.urandom(9)); codes[code] = q
            back = {"state": q["state"], **({"error": "access_denied"} if way.get("deny") else {"code": code})}
            self.send_response(302); self.send_header("location", q["redirect_uri"] + "?" + urllib.parse.urlencode(back)); self.end_headers()
    def do_POST(self):
        f = dict(urllib.parse.parse_qsl(self.rfile.read(int(self.headers["content-length"])).decode())); q = codes.pop(f["code"], None)
        ok = q and b64(hashlib.sha256(f["code_verifier"].encode()).digest()) == q["code_challenge"] and self.headers["authorization"] == "Basic " + base64.b64encode(b"geoau:secret").decode()
        if not ok: return self.give({"error": "invalid_grant"}, 400)
        now = int(time.time()); c = {"iss": IDP, "aud": "geoau", "sub": "s1", "iat": now, "exp": now + 300, "nonce": q["nonce"], "email": "ann@example.com", "email_verified": True, **way.get("claims", {})}
        self.give({"access_token": "a", "token_type": "Bearer", "id_token": token(c)})

class Browser:
    def __init__(self):
        self.jar = http.cookiejar.CookieJar(); self.o = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(self.jar))
    def go(self, path, data=None, **h):
        try: r = self.o.open(urllib.request.Request(path if path.startswith("http") else APP + path, data if data is None or isinstance(data, bytes) else urllib.parse.urlencode(data).encode(), h), timeout=15)
        except urllib.error.HTTPError as e: r = e
        self.head = r.headers; self.url = r.url; return r.status, r.read().decode()
    def token(self): return re.search(r'name="form" value="([0-9a-f]{64})"', self.go("/admin/keys")[1]).group(1)

def check(name, ok, got=""):
    global fails
    if not ok: fails += 1; print("FAIL", name, str(got)[:600])
def sign_in(want, name, **w):
    way.clear(); way.update(w); b = Browser(); s, t = b.go("/admin/login"); check(name, s == want, (s, t[-400:]))
    check(name + ", session", any("session" in c.name for c in b.jar) == (want == 200)); way.clear(); return b, t
def parts(fields):
    b = "xx" + os.urandom(8).hex(); o = b""
    for k, v in fields.items():
        f = f'; filename="f"' if isinstance(v, bytes) else ""; o += f'--{b}\r\nContent-Disposition: form-data; name="{k}"{f}\r\n\r\n'.encode() + (v if isinstance(v, bytes) else v.encode()) + b"\r\n"
    return o + f"--{b}--\r\n".encode(), {"Content-Type": "multipart/form-data; boundary=" + b}

threading.Thread(target=http.server.ThreadingHTTPServer(("127.0.0.1", 18112), Provider).serve_forever, daemon=True).start()
tmp = tempfile.TemporaryDirectory(); db = tmp.name + "/geoau.db"
env = {**os.environ, "GEOAU_DB": db, "GEOAU_REQUIRE_KEY": "true", "GEOAU_LISTEN": "127.0.0.1:18111", "GEOAU_URL": APP, "GEOAU_OIDC_ISSUER": IDP, "GEOAU_OIDC_CLIENT_ID": "geoau", "GEOAU_OIDC_CLIENT_SECRET": "secret", "GEOAU_ADMINS": "ann@example.com", "GEOAU_ADMIN_CLAIM": "groups=geo"}
cli = lambda *a, **e: subprocess.run([GEOAU, "--dir", DATA, *a], env={**env, **e}, capture_output=True, text=True)
def start(**e):
    p = subprocess.Popen([GEOAU, "--dir", DATA, "serve"], env={**env, **e}, stderr=open(tmp.name + "/log", "a"))
    for _ in range(150):
        try: urllib.request.urlopen(APP + "/healthz"); return p
        except OSError: time.sleep(.2)
    p.kill(); raise SystemExit("the server did not start: " + open(tmp.name + "/log").read()[-1500:])
srv = start()
try:
    b = Browser()
    for p in ["/admin", "/admin/keys", "/admin/docs/running", "/admin/docs/admin", "/admin/usage", "/admin/searches", "/admin/feedback", "/admin/activity", "/admin/appearance"]:
        s, t = b.go(p); check("closed " + p, s == 401 and "Create key" not in t and "<table" not in t, s)
    for p in ["/admin/keys", "/admin/keys/revoke", "/admin/logout", "/admin/appearance"]: check("closed post " + p, b.go(p, {"form": "x", "name": "y"})[0] == 401)
    for p in ["/docs/running", "/docs/admin"]: s, t = b.go(p); check("manual closed " + p, s == 401 and b.url == APP + "/admin" + p and "GEOAU_" not in t, (s, b.url))
    t = b.go("/docs")[1]; check("manuals not listed", "/docs/running" not in t and "/docs/admin" not in t and "Server operation" not in t)
    check("link to admin", 'href="/admin"' in b.go("/")[1])

    a, t = sign_in(200, "verified address"); check("lands on the overview", a.url == APP + "/admin" and "No faults" in t and "active API keys" in t, a.url)
    for p in set(re.findall(r'href="(/admin[^"#]*)"', t)): s, x = a.go(p); check("menu " + p, s == 200 and x.count('aria-current="page"') == 2 and x.count("<h1>") == 1, (s, p))
    check("manual names this server", APP + "/admin/callback" in a.go("/admin/docs/admin")[1]); check("no such manual", a.go("/admin/docs/x")[0] == 404)
    check("page headers", a.head["cache-control"] == "no-store" and "default-src 'none'" in a.head["content-security-policy"] and a.head["access-control-allow-origin"] is None, a.head)
    check("cookie flags", all(c.has_nonstandard_attr("HttpOnly") and c.get_nonstandard_attr("SameSite") == "Lax" for c in a.jar))
    sign_in(200, "group in the user details", claims={"email": None}, me={"groups": ["x", "geo"]})
    sign_in(200, "more audiences", claims={"aud": ["geoau", "other"], "azp": "geoau"})
    _, t = sign_in(403, "someone else", claims={"email": "<b>@example.com", "sub": "s1"}); check("refusal is escaped", "<b>@" not in t and "s1" in t, t)
    sign_in(403, "unverified address", claims={"email_verified": False})
    sign_in(403, "refused by the provider", deny=True)
    for n, w in {"wrong key": {"forge": 1}, "no signature": {"alg": "none"}, "signed with the client secret": {"alg": "HS256"}, "wrong nonce": {"claims": {"nonce": "x"}}, "expired": {"claims": {"exp": int(time.time()) - 60}},
                 "other issuer": {"claims": {"iss": "https://evil.example"}}, "other audience": {"claims": {"aud": "other"}}, "issued to another client": {"claims": {"aud": ["geoau", "other"], "azp": "other"}}}.items(): sign_in(502, n, **w)
    sign_in(403, "user details of another person", claims={"email": None}, me={"groups": ["geo"]}, me_sub="s2")
    check("answer without a start", Browser().go("/admin/callback?code=x&state=y")[0] == 400)
    check("empty state", Browser().go("/admin/callback?code=x&state=", Cookie="geoau_login=..")[0] == 400)
    v = Browser(); v.go(APP + "/healthz"); check("made-up session", v.go("/admin", Cookie="geoau_session=" + "0" * 48)[0] == 401)

    f = a.token(); s, t = a.go("/admin/keys", {"form": f, "name": "App <1>"}); k = re.search(r"geoau_[0-9a-f]{48}", t)
    check("key made", s == 200 and k and "App &lt;1&gt;" in t and "App <1>" not in t, t); k = k.group(0); H = {"Authorization": "Bearer " + k}
    check("key not shown again", k not in a.go("/admin/keys")[1])
    check("key works at once", a.go("/v1/search?q=36+Collins+St+Melbourne", **H)[0] == 200)
    a.go("/v1/search?q=zzz+qqq", **H)
    check("same name", "already a key" in a.go("/admin/keys", {"form": f, "name": "App <1>"})[1]); check("no name", "name of up to" in a.go("/admin/keys", {"form": f, "name": " "})[1])
    for p in ["/admin/keys", "/admin/keys/revoke", "/admin/logout"]: check("forged form " + p, a.go(p, {"form": "0" * 64, "name": "App <1>"})[0] == 403)
    other, _ = sign_in(200, "second session"); check("form of another session", other.go("/admin/keys", {"form": f, "name": "z"})[0] == 403)
    check("key still works", a.go("/v1/search?q=Melbourne", **H)[0] == 200)
    a.go("/admin/keys/revoke", {"form": f, "name": "App <1>"}); check("revoked at once", a.go("/v1/search?q=Melbourne", **H)[0] == 401); check("shown as revoked", "Revoked 20" in a.go("/admin/keys")[1])
    time.sleep(3)
    check("usage", "search" in a.go("/admin/usage")[1]); check("difficult searches", "zzz qqq" in a.go("/admin/searches")[1].lower()); check("feedback page", a.go("/admin/feedback")[0] == 200)
    t = a.go("/admin/activity")[1]; check("activity", all(x in t for x in ["Signed in", "Created key: App &lt;1&gt;", "Revoked key: App &lt;1&gt;", "ann@example.com"]), t)

    svg = b'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 4 1"><script>alert(1)</script><rect width="4" height="1"/></svg>'
    def look(form=f, **x): d, h = parts({"form": form, "name": "Acme & Co", "colour": "#ffdd00", "contact": "mailto:maps@example.com", "logo": b"", "icon": b"", **x}); return a.go("/admin/appearance", d, **h)
    check("forged appearance", look(form="0" * 64)[0] == 403 and "Acme" not in a.go("/")[1])
    s, t = look(logo=svg); check("appearance saved", s == 200 and "Saved." in t, t); t = a.go("/")[1]
    check("branded page", "<title>Acme &amp; Co: Aus" in t and "mailto:maps@example.com" in t and 'src="/logo?' in t and "Geoscape" in t and "OpenStreetMap" in t, t[:900])
    check("branded docs and API description", "Acme &amp; Co docs" in a.go("/docs")[1] and json.loads(a.go("/openapi.json")[1])["info"]["title"] == "Acme & Co"); check("colour", "--accent:#" in a.go("/site.css")[1])
    a.go("/logo"); check("logo can't run scripts", a.head["content-type"] == "image/svg+xml" and "sandbox" in a.head["content-security-policy"], a.head)
    for n, x in {"bad colour": {"colour": "red"}, "bad link": {"contact": "javascript:alert(1)"}, "bad image": {"logo": b"<html>"}, "large image": {"logo": b"<svg" + b" " * 300_000}}.items(): t = look(name="Other", **x)[1]; check(n, "Nothing was saved" in t and "Acme &amp; Co" in t, t[-900:])
    check("logo kept", 'src="/logo?' in a.go("/")[1]); look(no_logo="1", no_colour="1"); check("logo removed", a.go("/logo")[0] == 404 and "--accent:#" not in a.go("/site.css")[1])
    r = cli("brand", "--name", "From the CLI"); time.sleep(6); check("branding by command", "From the CLI" in a.go("/")[1], r)

    check("signs out", a.go("/admin/logout", {"form": f})[0] == 200 and a.go("/admin")[0] == 401)
    srv.terminate(); srv.wait(); srv = start(); check("session survives a restart", other.go("/admin")[0] == 200)
    srv.terminate(); srv.wait(); srv = start(GEOAU_ADMINS="bob@example.com"); check("session ends when the administrators change", other.go("/admin")[0] == 401)
    srv.terminate(); srv.wait(); srv = start(GEOAU_OIDC_ISSUER=""); check("no provider, no pages", other.go("/admin")[0] == 404 and 'href="/admin"' not in other.go("/")[1] and other.go("/docs/running")[0] == 404 and other.go("/admin/docs/running")[0] == 404)
    for e in [{"GEOAU_ADMINS": "", "GEOAU_ADMIN_CLAIM": ""}, {"GEOAU_URL": ""}, {"GEOAU_URL": "http://example.com"}]: check("refuses settings " + str(e), cli("serve", **e).returncode != 0)
    log = open(tmp.name + "/log").read(); check("no secrets in the log", "secret" not in log.replace("client secret", "") and k not in log, log[-500:]); check("no panics", "panic" not in log, log)
finally: srv.terminate(); srv.wait()
print("all passed" if not fails else f"{fails} failed"); sys.exit(fails > 0)
