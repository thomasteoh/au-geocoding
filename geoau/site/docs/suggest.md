# Autocomplete

`GET /v1/suggest`

Returns complete addresses for partial input.

## Parameters

| Parameter | Description |
|---|---|
| `q` | Partial input. Three or more characters are recommended. |
| `limit` | Maximum suggestions, 1 to 20. Default 6. |
| `places` | `false` excludes [landmarks and businesses](/docs/landmarks). |

```
curl -H "Authorization: Bearer YOUR_KEY" "https://HOST/v1/suggest?q=10+smith+st+coll"
```

## Behaviour

- Each suggestion is a full result with coordinates and `parts`. No second request is needed after selection.
- When the input includes a number, only streets containing that number are suggested.
- Streets and suburbs with the most addresses are listed first.
- `confidence` is omitted, because the input is incomplete. Text submitted without selecting a suggestion should be sent to [search](/docs/search).

## Form example

`/address-suggestions` represents a path on the application's own server that adds the key and forwards the request to `/v1/suggest`.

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
