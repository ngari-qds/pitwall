# Pitwall check-in service

Licensed public builds report in a few times a day: the licence (so the service can check its
signature), the BRAIN user id, an install id, the app version and the OS. Nothing about anyone's
research. The owner app lists the copies under **Settings → Session → Copies in use**.

The service is a Cloudflare Worker with one KV namespace, which the free plan covers.

## Set it up once

You need a Cloudflare account (free) and Node.js.

```bash
cd scripts/checkin-worker
npx wrangler login                          # opens the browser to sign in to Cloudflare
npx wrangler kv namespace create CHECKINS   # prints an id
```

Paste that id into `wrangler.toml` (`id = "…"`). `LICENSE_PUBKEY` there is already your licence
public key. Then set the owner token, a long random secret that only the owner app knows:

```bash
openssl rand -hex 32                        # copy the output; this is your owner token
npx wrangler secret put OWNER_TOKEN         # paste it when asked
npx wrangler deploy                         # prints the URL, e.g. https://pitwall-checkin.<you>.workers.dev
```

## Point the apps at it

**Public builds** report to the URL baked in at build time. Add it next to the other two
variables when you build a public release:

```bash
export PITWALL_LOCK=ladder,owner
export PITWALL_LICENSE_PUBKEY=yq7Zg96EoheebH1dhUd6YL7xJHe3nVjpqvm5afAG1yM
export PITWALL_CHECKIN_URL=https://pitwall-checkin.<you>.workers.dev
```

(PowerShell: `$env:PITWALL_CHECKIN_URL = "https://…"`.) Builds made without it report nothing.

**The owner app** reads the list. In Settings → Session → Copies in use, enter the same URL and the
owner token, then press Save. The token is kept in your OS keychain.

## What it checks

- `POST /checkin` accepts only a licence signed with your key, for the account that sends it.
  Anything else gets 403, so the list holds genuine licensed copies only.
- `GET /list` answers only with `Authorization: Bearer <owner token>`.
- Each copy is kept for a year after its last report.
