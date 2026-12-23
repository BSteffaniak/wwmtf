# Production deployment

Production uses one Fly Machine and one local Turso database on a Fly Volume:

```text
Browser -> Cloudflare -> Fly Proxy -> one Machine -> /data Fly Volume
```

The canonical URL is `https://wwmtf.hyperchad.dev`. The direct Fly hostname remains reachable for origin diagnostics.

## One-time setup

The intended setup is one protected GitHub workflow after credentials are added. No local OpenTofu or Fly bootstrap is required.

### 1. Create credentials

Create these credentials without placing their values in source control:

- A Cloudflare API token for the account containing `hyperchad.dev`. It needs account R2 bucket edit plus zone read, DNS edit, zone settings edit, and **Single Redirect Edit** (also labelled **Dynamic URL Redirects Write** in some Cloudflare token interfaces) for `hyperchad.dev`.
- R2 S3 credentials with object read/write access. Because the workflow creates the state bucket, these credentials must initially be account-scoped.
- A Google Cloud OAuth 2.0 **Web application** client whose exact authorized redirect URI is `https://wwmtf.hyperchad.dev/auth/google/callback`. Add a separate explicit development callback only for each development origin that is actually supported; do not use wildcard origins or callbacks.
- A Fly organization-scoped token that can create the application and its resources.
- A high-entropy OpenTofu state-encryption passphrase. Losing it makes state unreadable.

The Cloudflare management token, R2 S3 credentials, and Fly token are separate credentials.

### 2. Configure GitHub production environments

Create or open the protected GitHub environment named `production`, restrict it to the production branch, leave it without a required-reviewer rule, and add:

- `CLOUDFLARE_API_TOKEN`
- `CLOUDFLARE_ACCOUNT_ID`
- `TOFU_STATE_ACCESS_KEY_ID`
- `TOFU_STATE_SECRET_ACCESS_KEY`
- `TOFU_STATE_ENCRYPTION_PASSPHRASE`
- `WWMTF_GOOGLE_CLIENT_ID`
- `WWMTF_GOOGLE_CLIENT_SECRET`
- `FLY_API_TOKEN`
- `FLY_ORG`

Create or open a second environment named `production-approval`, restrict it to the production branch, add the designated required reviewer, and do not add secrets. Leave prevent-self-review disabled when the person who pushes must be able to approve that release.

### 3. Run Bootstrap Production

Run the `Bootstrap Production` workflow and approve the `production-approval` environment deployment. The workflow is idempotent and:

1. Creates or adopts the private `wwmtf-opentofu-state` R2 bucket.
2. Initializes encrypted, lock-protected OpenTofu state and imports the bootstrap-created bucket.
3. Creates or adopts the Fly app, volume, scheduled snapshots, public IPs, and certificate attachment.
4. Discovers Fly's actual IPv6 address and ownership TXT value.
5. Applies the Cloudflare DNS records and strict origin TLS.
6. Deploys one Machine and verifies both the Fly origin and canonical hostname.
7. Archives the encrypted infrastructure state under its immutable history prefix.

If the fixed state-bucket name is already owned by another Cloudflare account, change `state_bucket_name` consistently in `infra/deploy/state.tf`, `infra/deploy/backend.hcl.example`, and the two production preparation scripts before the first run.

## Routine operation

- Every successful `Validate` run caused by a push to `master` queues an independent application candidate for approval at the exact validated commit. Approval candidates do not block or cancel one another, so a reviewer can approve the latest candidate directly and reject or cancel older candidates without processing them in order.
- The credential-free `production-approval` GitHub environment must require approval from a designated reviewer. The secret-bearing `production` environment must not require a second review. After approval, deployment execution is non-cancellable: it snapshots the volume, deploys exactly one Machine, and checks the Fly and canonical endpoints.
- Run `Deploy Application` manually for recovery or an explicit redeploy. It uses the same approval gate, snapshots the volume by default, and supports opting out of that snapshot for the manual run only.
- `Deploy Infrastructure` and `Bootstrap Production` use the same approval environment but are not displaced by automatic application candidates.
- Application deploy, infrastructure apply, and bootstrap execution jobs share one `production` concurrency group, so production mutations cannot overlap. Waiting-for-approval jobs do not hold that execution lock.

The state bucket has a 365-day immutable `history/` prefix and a matching expiration rule. Live state and `.tflock` objects remain writable. OpenTofu encrypts state and saved plans with AES-GCM before upload. R2 does not provide S3 object versioning, so each infrastructure apply makes a server-side encrypted-state archive first.

## Cloudflare shared rules

The dynamic redirect and response compression phases are independently enabled and guarded. Before every infrastructure apply, `scripts/adopt-cloudflare-rulesets.sh` queries Cloudflare's `http_request_dynamic_redirect` and `http_response_compression` entry points. For each one:

- If none exists, OpenTofu creates it with the WWMTF rules.
- If an empty entry point exists, the workflow imports and adopts it.
- If an unmanaged entry point contains rules, the workflow stops before planning so it cannot delete unrelated rules. The redirect phase accepts the reviewed planning-poker baseline; the compression phase has no baseline.
- If OpenTofu already owns the entry point, planning proceeds normally.

If the guard finds existing rules, run the `Inventory Cloudflare Redirects` workflow. It exports the complete shared ruleset as a seven-day workflow artifact without printing it into logs. Model every exported rule in `infra/deploy/rules.tf`, then import the ruleset before applying.

After adoption, do not edit redirect rules in the Cloudflare dashboard. Add all redirects for `hyperchad.dev` to the authoritative OpenTofu ruleset.

The redirect preserves query strings and maps both `/games/wwmtf` and `/games/wwmtf/*` to the equivalent path on `https://wwmtf.hyperchad.dev`.

Cloudflare decompresses origin responses and re-compresses only content types on its default list, which excludes HyperChad's `application/vnd.hyperchad.view+json`. The compression rule compresses those views with Brotli or gzip for the WWMTF hostname, so the mobile apps receive them compressed. The Cloudflare API token needs zone permission to edit response compression rules.

Other shared phases—custom firewall, managed WAF, rate limiting, cache settings, and response-header transforms—remain independently disabled until their existing rules are inventoried and imported. The application and nginx continue to enforce their own hostname, method, origin, body-size, caching, and security-header boundaries in the meantime.

Turnstile remains disabled because registration verification is not integrated. `manage_turnstile = true` only provisions a widget and must not be enabled before application verification exists.

## Fly storage and snapshots

The database is always `/data/wwmtf.db`; never run more than one Machine against this volume. The Machine remains running because long-lived HyperChad SSE sessions have not been qualified for suspension.

Fly scheduled snapshots and pre-deploy snapshots are rollback protection, not an off-Fly backup service. The snapshot path creates `/data/backups/database.tar.gz` inside the volume so the database and sidecars are consistent when the volume snapshot is taken.

Restore a snapshot to a new, unattached volume with:

```sh
SNAPSHOT_ID=vs_... ./scripts/restore-volume-snapshot.sh
```

Follow the recovery obligations in `DEPLOYMENT.md` before attaching a restored volume to production.

## Runtime security

The container's internal nginx proxy exposes port 8080, validates the host and browser Fetch Metadata for same-origin POSTs, rate-limits migration POSTs and Google initiation/callback GETs, applies a 3 MiB request-body ceiling so the application's stricter 2 MiB decoded-avatar limit remains authoritative after multipart overhead, strips permissive CORS headers, and adds CSP/privacy/security headers. Safe GET/HEAD/OPTIONS navigation remains allowed regardless of `Sec-Fetch-Site`, which preserves ordinary external-return and direct navigation; POST requires `Sec-Fetch-Site: same-origin`. Native HTML form POSTs do not send `Origin` consistently, so nginx uses Fetch Metadata rather than requiring that optional header; the mobile apps are not browsers and send no Fetch Metadata, so nginx also admits a POST without `Sec-Fetch-Site` when it carries HyperChad's `x-hyperchad-csrf-token` header, which a page on another site cannot add without a CORS preflight that is never granted; API-style enhanced requests are additionally protected by HyperChad's CSRF header/cookie validation. CSP keeps resources and connections same-origin and permits form navigation only to the application itself and Google's account origin. The migration form deliberately omits an `action` attribute so HyperChad's form plugin leaves it to native browser submission; the full-response `303` can then navigate to Google without broadening `connect-src`. It forwards the authenticated HyperChad shared-state transport to the renderer-neutral application on `127.0.0.1:8343`; production does not enable HyperChad's separate broadcast renderer SSE channel. Every request receives an `X-Request-ID`; nginx access logs include that ID, upstream status and timing, and the secret-free shared-state diagnostic classification when present. The application logs its release and Fly Machine identity at startup. Builds that explicitly enable the non-default `metrics` feature expose secret-safe aggregate counters from `/metrics`; transport logs and metrics must never include session, CSRF, invitation, OIDC state/nonce/code/token/subject, source-picture URL, rack, bag, or canonical-event values.

Production fails closed unless configured with:

- `WWMTF_PRODUCTION_MODE=true`
- `WWMTF_DATABASE_PATH=/data/wwmtf.db`
- `WWMTF_PUBLIC_BASE_URL=https://wwmtf.hyperchad.dev`
- `WWMTF_GOOGLE_CLIENT_ID` and `WWMTF_GOOGLE_CLIENT_SECRET` supplied as staged Fly secrets by the protected deployment workflow
- `WWMTF_DEV_MODE` absent or false

## Launch checks

After bootstrap, manually verify Google login, existing-account migration, invitation redemption, two-player live updates, a persisted turn, and persistence across a redeploy. Confirm Cloudflare does not cache application responses and logs do not expose invitation, session, CSRF, OIDC state/nonce/code/token/subject, source-picture URL, rack, bag, or canonical-event secrets.

The direct `<app>.fly.dev` origin remains reachable. Cloudflare controls are defense in depth, not the application's only authentication or authorization boundary.
