# Licences: who may use Pitwall

Pitwall can be built so that only people you allow can use it. Each person gets a **licence**: a
short signed note that says *this BRAIN account may use Pitwall until this date*. The app checks
it after every BRAIN sign-in. A licence works only for the account it names, and nobody can make
one without your private signing key.

Builds made **without** a public key (every development build, and release builds while the
`PITWALL_LICENSE_PUBKEY` variable is unset) ask for no licence.

## Once: make your signing key

```sh
pitwall license keygen
```

This writes `license-signing.key` to your data folder (readable only by you) and prints the
**public key**. Back the key file up somewhere safe. Lose it and you cannot issue licences for
builds that trust it; leak it and anyone can.

Then build with the public key:

- **GitHub Actions** (the release workflow): add a repository *variable* (not a secret; the
  public key is not secret) named `PITWALL_LICENSE_PUBKEY` under Settings → Secrets and
  variables → Actions → Variables. Every installer built after that asks for a licence.
- **Locally**: `PITWALL_LICENSE_PUBKEY=<public key> pnpm tauri build`.

## For each person you allow

1. They install Pitwall and sign in to BRAIN. The app shows **Licence needed** with their BRAIN
   user id and a Copy button. They send you that id.
2. You issue a licence:

   ```sh
   pitwall license issue --user AB12345 --name "Jane Doe" --days 365
   ```

   (`--never` for no end date; `--key FILE` if your key is elsewhere.)
3. Send them the printed text (`PITWALL1.…`). They paste it into the app and press **Activate**.
   Line breaks from an email do not matter.

Check one any time: `pitwall license verify --user AB12345 'PITWALL1.…'`.

## Renewing and ending access

- The app warns from 14 days before a licence ends. Issue a new one; they paste it in
  Settings → Session → *Paste a renewed licence* (or on the licence screen once it has ended).
- There is no server, so a licence cannot be withdrawn early. Keep them short (90–365 days) for
  people you are unsure about; to cut everyone off at once, build with a new key pair.
- Moving the computer's clock back does not revive an ended licence: the app remembers the
  latest time it has seen.

## What this does and does not protect

It stops a copied installer from being useful to anyone you did not license, and it ties each
licence to one BRAIN account. It does not stop someone who rebuilds Pitwall from its source code
or patches the program: protecting the source is a separate step.
