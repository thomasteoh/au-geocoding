# Autocomplete

`GET /v1/suggest`

Suggests complete addresses as someone types. Send the text on each keystroke, after about three letters.

| Parameter | Meaning |
|---|---|
| `q` | What has been typed so far. |
| `limit` | The most suggestions, 1 to 20. The default is 6. |
| `places` | Send `false` to leave out [landmarks and businesses](/docs/landmarks). |

```
curl -H "Authorization: Bearer YOUR_KEY" "https://HOST/v1/suggest?q=10+smith+st+coll"
```

Each suggestion is a full result, with coordinates and `parts`. You don't need a second call when the user picks one.

Once a number is typed, geoau suggests streets that have that number. Streets and suburbs with the most addresses come first.

Suggestions have no `confidence`, because the text isn't finished. If someone ignores the suggestions and submits their own text, send it to [search](/docs/search).

## Add it to a form

Here `/address-suggestions` is a path on your own server that adds your key and passes the request on to `/v1/suggest`. A key in the page itself would be public.

```html
<input id="address" list="found" autocomplete="off">
<datalist id="found"></datalist>
<script>
  const box = document.querySelector("#address"), found = document.querySelector("#found");
  let turn = 0;
  box.addEventListener("input", async () => {
    if (box.value.length < 3) return;
    const mine = ++turn;
    const r = await fetch("/address-suggestions?q=" + encodeURIComponent(box.value));
    const { results } = await r.json();
    if (mine !== turn) return; // a newer keystroke has already answered
    found.replaceChildren(...results.map(p => new Option(p.address, p.address)));
  });
</script>
```
