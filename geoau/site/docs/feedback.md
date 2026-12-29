# Feedback

`POST /v1/feedback`

Records an incorrect result for review by the server operator.

| Field | Description |
|---|---|
| `query` | The query that was sent. |
| `expected` | The correct result. |
| `comment` | Additional information. |

```
curl -H "Authorization: Bearer YOUR_KEY" -H "Content-Type: application/json" "https://HOST/v1/feedback" \
  -d '{"query": "12 smith st foo", "expected": "12 Smith Street, Footscray VIC 3011", "comment": "Foo is a local name"}'
```

Feedback is retained for 90 days. See [Logging](/docs/privacy).
