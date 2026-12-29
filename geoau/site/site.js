"use strict";
const $ = (s, r = document) => r.querySelector(s);
document.querySelectorAll(".host").forEach(e => { e.textContent = location.host; });
for (const c of document.querySelectorAll("pre code")) c.innerHTML = c.innerHTML.replaceAll("https://HOST", location.origin);
{ const c = $("#curl"); if (c) c.innerHTML = c.innerHTML.replace("https://", location.protocol + "//"); }
const copy = (b, t) => { b.onclick = async () => { await navigator.clipboard.writeText(t()); b.textContent = "Copied"; setTimeout(() => { b.textContent = "Copy"; }, 1500); }; };
document.querySelectorAll("[data-copy]").forEach(b => copy(b, () => $(b.dataset.copy).textContent));
document.querySelectorAll(".prose pre").forEach(p => { const d = document.createElement("div"), b = document.createElement("button"); d.className = "code"; p.replaceWith(d); b.type = "button"; b.textContent = "Copy"; d.append(p, b); copy(b, () => p.textContent); });
const form = $("#f");
if (form) {
  const q = $("#q"), list = $("#list"), out = $("#out"); let at = -1, items = [], turn = 0, timer;
  const el = (t, c, x) => { const e = document.createElement(t); if (c) e.className = c; if (x != null) e.textContent = x; return e; };
  const get = async u => { const r = await fetch(u), j = await r.json(); if (!r.ok) throw new Error(j.error?.message || "The search failed."); return j; };
  const close = () => { list.hidden = true; q.setAttribute("aria-expanded", "false"); q.removeAttribute("aria-activedescendant"); at = -1; };
  const mark = i => { at = i; [...list.children].forEach((e, k) => e.setAttribute("aria-selected", k === i)); if (i >= 0) { q.setAttribute("aria-activedescendant", "o" + i); q.value = items[i].address; } };
  const WORDS = { exact: "matched", alias: "known by another name", corrected: "corrected", in_range: "part of a range", inferred: "filled in", not_found: "not found", conflict: "does not agree" };
  const SURE = { exact: "Exact match.", high: "High confidence.", medium: "Medium confidence. Check before using.", low: "Low confidence. Needs a person to check." };
  const TONE = { exact: "exact", alias: "exact", in_range: "exact", corrected: "medium", inferred: "medium", not_found: "low", conflict: "low" };
  const show = (d, many) => {
    out.replaceChildren(); const p = d.results[0];
    if (!p) { out.append(el("p", "say not_found", "Nothing found. Check the spelling, or add a suburb or postcode.")); return; }
    if (many) { out.append(el("p", "say", "Several places fit. Which one?")); const u = el("ul", "others"); for (const r of d.results) { const b = el("button", "", r.address); if (r.category) b.append(el("small", "", r.category)); b.type = "button"; b.onclick = () => show({ ...d, results: [r] }); const l = el("li"); l.append(b); u.append(l); } out.append(u); }
    else {
      const [a, b] = p.address.split(/, (?=[^,]*$)/), s = el("div", "sign", b ? a : p.address); if (b) s.append(el("small", "", b)); out.append(s);
      const c = el("p", "say"); if (p.confidence) c.append(el("span", "level " + p.confidence, SURE[p.confidence])); if (p.distance_m != null) c.append(`${p.distance_m} m from that point.`); out.append(c);
      if (p.category) out.append(el("p", "kind", p.category[0].toUpperCase() + p.category.slice(1) + (p.street_address ? `. Street address: ${p.street_address}` : p.nearest_address ? `. Nearest address: ${p.nearest_address}` : "")));
      if (p.match) { const u = el("ul", "how"); for (const [k, v] of Object.entries(p.match)) { const l = el("li"); l.append(el("b", "", k.replace("_", " ")[0].toUpperCase() + k.replace("_", " ").slice(1)), " ", el("span", TONE[v], WORDS[v])); u.append(l); } out.append(u); }
      if (p.notes) { const u = el("ul", "notes"); p.notes.forEach(n => u.append(el("li", "", n))); out.append(u); }
      const { lat, lon } = p.location, m = el("p", "meta", `${lat.toFixed(6)}, ${lon.toFixed(6)}, ${p.accuracy === "place" ? "from " + (p.source || "OpenStreetMap") : "placed at the " + p.accuracy}. `), l = el("a", "", "Open a map"); l.href = `https://www.openstreetmap.org/?mlat=${lat}&mlon=${lon}#map=18/${lat}/${lon}`; l.rel = "noopener noreferrer"; m.append(l); out.append(m);
    }
    const x = el("details"); x.append(el("summary", "", `See the response (${d.took_ms} ms on the server)`)); const pre = el("pre"); pre.append(el("code", "", JSON.stringify(d, null, 2))); x.append(pre); out.append(x);
  };
  const run = async t => { const n = ++turn; clearTimeout(timer); close(); if (!t.trim()) return; const c = t.match(/^\s*(-?\d+\.\d+)[,\s]+(\d+\.\d+)\s*$/);
    try { const d = await get(c ? `/v1/reverse?lat=${c[1]}&lon=${c[2]}` : "/v1/search?q=" + encodeURIComponent(t)); if (n === turn) show(d, d.status === "ambiguous"); } catch (e) { if (n === turn) out.replaceChildren(el("p", "say not_found", e.message)); } };
  q.oninput = () => { clearTimeout(timer); const n = ++turn, t = q.value; if (t.trim().length < 3) return close(); timer = setTimeout(async () => { try { const d = await get("/v1/suggest?q=" + encodeURIComponent(t)); if (n !== turn) return; items = d.results; list.replaceChildren(...items.map((r, i) => { const l = el("li", "", r.address); if (r.category) l.append(el("small", "", r.category)); l.id = "o" + i; l.setAttribute("role", "option"); l.onmousedown = e => { e.preventDefault(); q.value = r.address; run(r.address); }; return l; })); at = -1; list.hidden = !items.length; q.setAttribute("aria-expanded", String(!!items.length)); } catch { close(); } }, 70); };
  q.onkeydown = e => { if (list.hidden) return; if (e.key === "ArrowDown" || e.key === "ArrowUp") { e.preventDefault(); const n = items.length; mark(e.key === "ArrowDown" ? (at + 1) % n : (at + n - (at < 0 ? 0 : 1)) % n); } else if (e.key === "Escape") close(); };
  q.onblur = close; form.onsubmit = e => { e.preventDefault(); run(q.value); };
  document.querySelectorAll(".tries button").forEach(b => { b.onclick = () => { q.value = b.textContent; run(q.value); }; });
}
