# Errors

An error has an HTTP status, a code and a message describing the correction required.

```json
{ "error": { "code": "bad_request", "message": "Unknown parameter 'limt'. This endpoint takes q, limit.", "docs": "/docs/errors" } }
```

| HTTP | Code | Cause |
|---|---|---|
| 400 | `bad_request` | A parameter is missing, unrecognised or out of range. |
| 401 | `bad_key` | The key is invalid or revoked. |
| 401 | `key_required` | No key was sent. |
| 404 | `no_such_address` | No address has the given id. |
| 404 | `no_such_endpoint` | The path does not exist. |
| 413 | `too_many_rows` | The batch exceeds the row limit. |
| 429 | `slow_down` | The limit for requests without a key was exceeded. `Retry-After` gives the wait in seconds. |
| 500 | `internal` | Server error. The request can be retried once. |
| 503 | `no_data` | The server has no address data yet. |

A search without a match is not an error. It returns HTTP 200 with the status `not_found`.
