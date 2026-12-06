// Pitwall check-in service (Cloudflare Worker).
//
// POST /checkin  — a licensed copy reports in: { license, user, install, version, os, arch }.
//                  The licence's Ed25519 signature is verified with your public key and its account
//                  must match `user`, so only genuine licensed copies are recorded.
// GET  /list     — every copy's last report, for the owner app (Authorization: Bearer OWNER_TOKEN).
//
// Bindings (see README.md): KV namespace CHECKINS; variables LICENSE_PUBKEY (your public key,
// base64url) and OWNER_TOKEN (a long random secret, also pasted into the owner app).

const PREFIX = 'PITWALL1';

function b64url(s) {
  const pad = '='.repeat((4 - (s.length % 4)) % 4);
  const bin = atob((s + pad).replace(/-/g, '+').replace(/_/g, '/'));
  return Uint8Array.from(bin, (c) => c.charCodeAt(0));
}

async function verifyLicence(text, pubkey) {
  const parts = String(text || '').replace(/\s+/g, '').split('.');
  if (parts.length !== 3 || parts[0] !== PREFIX) return null;
  const payload = b64url(parts[1]);
  const sig = b64url(parts[2]);
  let key;
  try {
    key = await crypto.subtle.importKey('raw', b64url(pubkey), { name: 'Ed25519' }, false, ['verify']);
  } catch {
    key = await crypto.subtle.importKey('raw', b64url(pubkey), { name: 'NODE-ED25519', namedCurve: 'NODE-ED25519' }, false, ['verify']);
  }
  const algo = key.algorithm.name === 'Ed25519' ? { name: 'Ed25519' } : { name: 'NODE-ED25519' };
  const ok = await crypto.subtle.verify(algo, key, sig, payload);
  if (!ok) return null;
  try {
    return JSON.parse(new TextDecoder().decode(payload));
  } catch {
    return null;
  }
}

const json = (body, status = 200) =>
  new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } });

const clip = (v, n) => (typeof v === 'string' ? v.slice(0, n) : null);

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    if (request.method === 'POST' && url.pathname === '/checkin') {
      let body;
      try {
        body = await request.json();
      } catch {
        return json({ error: 'bad json' }, 400);
      }
      const licence = await verifyLicence(body.license, env.LICENSE_PUBKEY);
      if (!licence) return json({ error: 'not a valid licence' }, 403);
      const user = String(body.user || '').trim();
      if (!user || user.toLowerCase() !== String(licence.user).trim().toLowerCase()) {
        return json({ error: 'licence is for another account' }, 403);
      }
      const install = clip(body.install, 40) || 'unknown';
      const key = `c:${user.toLowerCase()}:${install}`;
      const now = Math.floor(Date.now() / 1000);
      const before = await env.CHECKINS.get(key, 'json');
      const row = {
        user: String(licence.user),
        name: licence.name ?? null,
        licenseId: licence.id ?? null,
        expires: licence.expires ?? null,
        install,
        version: clip(body.version, 20),
        os: clip(body.os, 20),
        arch: clip(body.arch, 20),
        firstSeen: before?.firstSeen ?? now,
        lastSeen: now,
      };
      // Kept for a year after the last report.
      await env.CHECKINS.put(key, JSON.stringify(row), { expirationTtl: 365 * 86400 });
      return json({ ok: true });
    }
    if (request.method === 'GET' && url.pathname === '/list') {
      const auth = request.headers.get('authorization') || '';
      if (!env.OWNER_TOKEN || auth !== `Bearer ${env.OWNER_TOKEN}`) return json({ error: 'unauthorized' }, 401);
      const rows = [];
      let cursor;
      do {
        const page = await env.CHECKINS.list({ prefix: 'c:', cursor });
        for (const k of page.keys) {
          const v = await env.CHECKINS.get(k.name, 'json');
          if (v) rows.push(v);
        }
        cursor = page.list_complete ? undefined : page.cursor;
      } while (cursor);
      return json(rows);
    }
    return json({ error: 'not found' }, 404);
  },
};
