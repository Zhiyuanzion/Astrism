# Astrism Relay

Optional, self-hosted Cloudflare Worker. There is no Astrism-operated relay,
default relay URL, public registration service, or dependency on the author's
Cloudflare account. Direct LAN/Tailscale connections remain available.

## Deploy your own

From this directory, with Node.js and your own Cloudflare account:

```sh
npm ci
npx wrangler login
npm run deploy
npx wrangler secret put RELAY_HOST_KEY
```

Set a strong random host key when prompted. The Worker refuses desktop
registration without this key. It needs a SQLite-backed Durable Object (available
on Workers Free) and the generated static assets. Check your account's usage and
quotas. You may use the HTTPS workers.dev hostname from deployment or configure
a custom domain yourself. Nothing is deployed automatically.

In Astrism desktop, open **Settings → Core / Updates → Remote connection →
自建中继**. Enter the HTTPS Worker origin and host key, connect, and copy the remote
pairing link. Paste it in Astrism Remote on Android, or open it in a mobile browser.
The desktop and phone both connect outward; there is no port forwarding. If direct
access was disabled, desktop creates only a private loopback listener.

Stopping the relay revokes the pairing. Starting it again generates a fresh
secret. Existing Agent turns continue on the desktop. The relay host key is
separate from the phone pairing secret and never goes in the phone link.

## Data flow and trust

Desktop and phone connect over WebSockets to the same Durable Object. The
opaque routing ID is a SHA-256 derivative of a random 256-bit pairing secret; the
secret itself stays in the fragment of the pairing URL. Each connection
exchanges fresh random nonces, derives separate directional keys using
HKDF-SHA-256 and authenticates AES-256-GCM frames with strictly increasing
directional counters. Application requests, replies and events are inside
encrypted frames. The Worker sees connection metadata and ciphertext, and
forwards only to paired sockets. It does not store conversation content or
handle Agent/API provider credentials.

Android's relay mode uses the same UI bundled in the installed APK rather than
executing JavaScript from the Worker. Browser access instead trusts the
self-hosted relay's static frontend delivery, including whoever can modify that
deployment. Use your own Worker and only share the pairing link with your devices.
A relay cannot prevent denial of service; interrupted connections re-pair transport
sessions with fresh encryption keys. Failed in-flight operations are not retried
automatically.

## Local integration test

```sh
npm ci
npm run dev -- --local --ip 127.0.0.1 --port 8876 --var RELAY_HOST_KEY:fixture-only-secret
```

In a separate terminal at the Astrism repository root:

```powershell
$env:ASTRISM_RELAY_LOCAL = "http://127.0.0.1:8876"
$env:ASTRISM_RELAY_HOST_KEY = "fixture-only-secret"
cargo test --locked --manifest-path src-tauri/Cargo.toml --lib relay_worker_webcrypto_roundtrip -- --ignored --nocapture
```

This exercises the actual Worker, Rust and WebCrypto transports against a local
fixture API without making a model request or deploying a cloud service.
