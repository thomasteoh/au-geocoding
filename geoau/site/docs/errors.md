# Errors

Errors have an HTTP status and a short code. The message says what to change.

```json
{ "error": { "code": "bad_request", "message": "Unknown parameter 'limt'. This endpoint takes q, limit.", "docs": "/docs/errors" } }
```

| HTTP | Code | What happened |
|---|---|---|
| 400 | `bad_request` | Something is missing, misspelt or out of range. |
| 401 | `bad_key` | The key is wrong or was revoked. |
| 401 | `key_required` | This server doesn't take requests without a key. |
| 404 | `no_such_address` | No address has that id. |
| 404 | `no_such_endpoint` | The URL is wrong. |
| 413 | `too_many_rows` | The batch is over your limit. |
| 429 | `slow_down` | You've passed the rate limit. Wait for `Retry-After` seconds. |
| 500 | `internal` | Something broke here. Retry once. |

A search that finds nothing is not an error. It returns HTTP 200 with the status `not_found`.
