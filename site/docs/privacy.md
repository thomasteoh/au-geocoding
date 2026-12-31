# Logging

Queries that do not produce a confident result are logged to support improvements to matching.

| Record | Retention |
|---|---|
| Text of searches that returned `medium`, `low`, `ambiguous` or `not_found`, with the best result and a count | 90 days |
| [Feedback](/docs/feedback) submissions | 90 days |
| Daily totals by endpoint and result | Until deleted |
| [Administrators'](/docs/admin) sign-ins and changes, with name and time | Until deleted |

Records of searches exclude IP addresses, keys and the time of day. Searches that returned `exact` or `high`, and all autocomplete, reverse geocoding and suburb requests, are not logged.

An address can identify a person. `log=false` excludes a search from the log.

```
curl -H "Authorization: Bearer YOUR_KEY" "https://HOST/v1/search?q=12+smith+st+nowhere&log=false"
```

Batch requests follow the same rules. The `log` parameter is not available for batches.

This page covers geoau only. A web server or proxy in front of it may keep separate logs.
