# Administration

The administration pages at `/admin` manage API keys and the appearance of the website, and show usage. Administrators sign in with an OpenID Connect provider chosen by the server operator. geoau stores no passwords. Without a provider, the pages do not exist and the same tasks are done on the [command line](#command-line).

| Page | Function |
|---|---|
| Overview | Faults, data versions, update and backup settings, and activity of the last 7 days |
| API keys | Create and revoke API keys. A new key is shown once. |
| Usage | Requests by endpoint, result and day, for 30 days |
| Difficult searches | The most frequent searches without a confident result |
| Feedback | Submitted [feedback](/docs/feedback) |
| Activity | Sign-ins and changes, with the administrator's name |
| Appearance | [Branding](#branding) |
| Manuals | This page and [Server operation](/admin/docs/running). They are shown to signed-in administrators only, and are also in the source repository under `site/docs`. |

## Setting up sign-in

1. A web application (confidential client, authorization code flow) is registered with the provider. The redirect address is `https://HOST/admin/callback`.
2. The server is started with the settings below.

| Environment variable | Purpose |
|---|---|
| `GEOAU_URL` | Public address of the server, such as `https://geoau.example.com` |
| `GEOAU_OIDC_ISSUER` | Issuer URL. The provider's description is read from `/.well-known/openid-configuration` below it. |
| `GEOAU_OIDC_CLIENT_ID` | Client id |
| `GEOAU_OIDC_CLIENT_SECRET` | Client secret. Omitted for a public client. |
| `GEOAU_OIDC_CLIENT_SECRET_FILE` | File containing the client secret, as an alternative |
| `GEOAU_OIDC_SCOPES` | Scopes requested. Default: `openid email profile` |
| `GEOAU_ADMINS` | Administrators, separated by commas: email addresses or subject ids |
| `GEOAU_ADMIN_CLAIM` | Claim that identifies administrators, such as `groups=geoau-admins` |

`GEOAU_ADMINS`, `GEOAU_ADMIN_CLAIM` or both are required. Any other user of the provider is refused.

An email address is accepted only if the provider marks it as verified (`email_verified`). Some providers, including Microsoft Entra ID, do not send that claim. The subject id or a group or role claim is used in that case. The page shown to a refused user contains their subject id.

A claim can hold one value or a list. It is read from the ID token and from the user information endpoint. Some providers send groups only if an additional scope is requested.

| Provider | Issuer |
|---|---|
| Keycloak | `https://KEYCLOAK/realms/REALM` |
| Microsoft Entra ID | `https://login.microsoftonline.com/TENANT_ID/v2.0` |
| Google | `https://accounts.google.com` |
| Okta | `https://ORGANISATION.okta.com` |
| Authentik | `https://AUTHENTIK/application/o/APPLICATION/` |

The issuer must match the value the provider reports exactly, including a final slash. It must use HTTPS with a publicly trusted certificate, except on `localhost`.

## Sessions

A session lasts eight hours. All sessions end when the issuer, the client id or the list of administrators changes. Removing a user at the provider does not end a session in progress.

## Branding

| Setting | Effect |
|---|---|
| Name | Page titles, and the top of each page if there is no logo |
| Accent colour | Links and buttons. The shade is adjusted for legibility, separately for light and dark display. |
| Contact link | A link at the top of each page |
| Logo, browser tab icon | SVG, PNG, WebP or JPEG, up to 256 KB each |

The attribution at the foot of each page is required by the data licences and cannot be removed.

## Command line

```
geoau key add "Billing system"
geoau key list
geoau key revoke "Billing system"
geoau brand --name "Example Maps" --colour "#005a9c" --contact mailto:maps@example.com
geoau brand --logo logo.svg --icon icon.png
geoau brand --logo ""
geoau report
```

An empty value restores the default. In a container, an image is read from standard input: `docker compose exec -T geoau geoau brand --logo - < logo.svg`. Changes take effect within five seconds.
