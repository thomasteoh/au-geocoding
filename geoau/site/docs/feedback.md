# Report a wrong answer

`POST /v1/feedback`

Tell us what you searched for and what you expected.

```
curl -H "Authorization: Bearer YOUR_KEY" -H "Content-Type: application/json" "https://HOST/v1/feedback" \
  -d '{"query": "12 smith st foo", "expected": "12 Smith Street, Footscray VIC 3011", "comment": "Locals call it Foo"}'
```

The person running the server reads these beside the [searches geoau had trouble with](/docs/privacy).
