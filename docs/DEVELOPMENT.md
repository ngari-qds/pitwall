# Developing and testing Pitwall

How to build Pitwall from source, run its tests, and try every part of it against the mock BRAIN
server, on any Linux distribution, macOS or Windows. Installing it for daily use and packaging it for
others is in [INSTALL.md](INSTALL.md).

## 1. Prerequisites

`scripts/setup-deps.sh` installs what is missing on Linux (pacman, apt, dnf or zypper) and macOS
(Homebrew), and only that; `--check` reports without changing anything:

```bash
git clone https://github.com/ngari-qds/next-gen.git pitwall && cd pitwall
scripts/setup-deps.sh --check     # what is missing
scripts/setup-deps.sh             # install it
```

It covers: the WebKitGTK 4.1 build packages (Linux), the Xcode command line tools (macOS, checked),
rustup with the toolchain `rust-toolchain.toml` pins, Node.js 22 or newer, pnpm, Python 3 with NumPy,
poppler, a Chromium-family browser, and a check that the OS keychain keeps a secret. On Windows,
`scripts\build-installers.ps1` installs its own prerequisites with winget.

Only rustup reads `rust-toolchain.toml`: if your distribution's own `rust` package is installed,
put `~/.cargo/bin` first on `PATH` (`which -a cargo` must list it first). Node.js 25 and newer no
longer bundle corepack; the script then installs pnpm with mise or npm instead.

## 2. Build and test

```bash
pnpm install --frozen-lockfile
pnpm --filter @pitwall/desktop build     # the web assets the desktop binary embeds; it will not compile without them
cargo test --workspace --locked          # every "test result:" line should say ok
pnpm -r typecheck && pnpm -r test        # includes WCAG contrast checks for both themes
```

To run the desktop app in development mode, with hot reload of the UI:

```bash
pnpm --filter @pitwall/desktop tauri dev
```

## 3. Try everything against the mock BRAIN

The repository includes a mock BRAIN server. With it you can exercise sign-in, sync, PnL, integrity and correlation without an account and without spending any API calls. Use a separate `PITWALL_HOME` for it, so it never touches your real data. Your real session is separate in any case, because keychain entries are stored per email address.

Terminal 1:

```bash
MOCK_ALPHAS=200 cargo run -p pw-mock-brain --example serve      # listens on http://127.0.0.1:8787
```

Terminal 2:

```bash
export PITWALL_BRAIN_URL=http://127.0.0.1:8787 PITWALL_HOME=/tmp/pitwall-mock
pitwall login --email researcher@example.com      # password: mock-password
pitwall status
pitwall alphas sync --set all                     # all 200 alphas in 2 requests (the default fetches submitted ones)
pitwall alphas list --sort sharpe --limit 5
pitwall alphas integrity EXIST00016               # approximate: no daily PnL yet
pitwall alphas pnl                                # daily PnL for all 200
pitwall alphas integrity EXIST00016               # now "from daily PnL", with skew, kurtosis and effective trials
pitwall alphas correlated EXIST00016 --top 5
PITWALL_BRAIN_URL=http://127.0.0.1:8787 PITWALL_HOME=/tmp/pitwall-mock pitwall-app   # the desktop app, same account
pitwall logout --forget                           # removes the mock's keychain entries
```

To try the biometric flow too, start the mock with `MOCK_BIOMETRIC=1`. The check approves itself 10 seconds after it is requested. `pitwall login` opens the link in your default browser; `PITWALL_NO_BROWSER=1` stops the CLI from opening it and prints the link instead.

### 3.1 Missions, campaigns and Osmosis against the mock

With the mock still running (and the same two variables set), the research tools work end to end. The mock's catalog is small (price-volume and news fields), so plans stay small too.

```bash
pitwall catalog sync --fields                                  # the generator picks fields from the local catalog
pitwall mission plan "USA single field and single dataset alphas, 40 sims"
pitwall mission plan                                           # no words: Pitwall recommends a mission
pitwall mission list
pitwall mission show <mission-id>                              # the plan: campaigns, structure mix, budgets, why
pitwall mission start <mission-id> --run                       # runs in the foreground; Ctrl-C pauses safely
pitwall run                                                    # resumes exactly where it stopped
pitwall campaign list
pitwall campaign show <campaign-id>                            # the funnel, rejections by gate, the journal
pitwall campaign candidates <campaign-id> --stage described    # the shortlist
pitwall campaign dossier <candidate-id>                        # description, funnel trail and statistics
pitwall task list
pitwall osmosis scopes                                         # needs submitted alphas with daily PnL (run `pitwall alphas pnl`)
pitwall osmosis compare                                        # every method side by side, with a recommendation
pitwall osmosis plan                                           # saves the recommended allocation
pitwall osmosis apply <plan-id> --dry-run                      # what would change
pitwall osmosis apply <plan-id>                                # sets the points (on the mock)
```

In the desktop app the same flow is on **Mission Control** (Ctrl+2: describe what you want or press *Recommend for me*, edit the plan, press **Start mission**) and **Portfolio** (Ctrl+5). Nothing is ever submitted.

The mock uses its own device binding, separate from your real account's, because the binding is kept per BRAIN server.

### 3.2 The AI crew (optional)

Everything above works without AI: each Pit Crew role has a deterministic fallback. To let the crew plan, propose, critique, refine and write:

```bash
pitwall ai key                      # paste your Anthropic API key (hidden); it goes to the OS keychain
pitwall ai models                   # the models your key offers; the newest most capable one is used unless you choose
pitwall ai status                   # which crew answers, the privacy mode, tokens used today
pitwall ai set --privacy provider-full  # optional: lets the Scrutineer and Analyst see candidate expressions
pitwall ai log                      # every request: when, which role, which model, tokens, the start of what was sent
```

Pitwall has no server of its own and uploads nothing. With AI on, each request goes over HTTPS straight from this computer to the provider you chose (here Anthropic), under your own API key. The default privacy mode, *AI provider: no expressions*, sends your words, catalog descriptions and aggregate statistics, never alpha expressions. To keep everything on this machine, run a local model with Ollama instead:

```bash
# Install Ollama from https://ollama.com (or your distribution's package), then:
ollama pull <a model that supports structured output>
pitwall ai set --provider local --privacy local
```

The desktop app has the same settings under Settings → **AI & crew**.

### 3.3 Use Pitwall from Claude Code (MCP)

Outside agents can read your research database and propose work through `pitwall mcp`. Sign in first, then register it once:

```bash
claude mcp add pitwall -- pitwall mcp
```

Any MCP client that launches a local command works the same way: the command is `pitwall` (with its full path if the client does not search `~/.local/bin`) and the argument is `mcp`. For example, in a client's JSON configuration:

```json
{ "mcpServers": { "pitwall": { "command": "/home/YOU/.local/bin/pitwall", "args": ["mcp"] } } }
```

Agents can propose a mission (a draft you start yourself) or an expression for a running campaign (it waits in the journal: approve it in Mission Control or with `pitwall campaign approve <entry>`). They cannot submit, start, change budgets or delete. What they read follows your privacy mode, and every call appears in `pitwall ai log`.

## 4. Your real BRAIN account

Run these in order in a terminal inside your desktop session (the keychain lives on its D-Bus). None of them submits anything or runs a simulation.

```bash
pitwall doctor                    # 1. machine check (it never signs you in)
pitwall login                     # 2. your email and password; a biometric check, if BRAIN asks for one, opens in your browser
pitwall status                    # 3. no network: session and local database
pitwall whoami                    # 4. one request to BRAIN
pitwall quota
pitwall probe                     # 5. read-only API discovery; writes ~/.local/share/pitwall/probe-report.json
pitwall catalog sync              # 6. operators and datasets for USA·1·TOP3000 (add --fields for data fields)
pitwall alphas sync               # 7. your submitted alphas, live ones with daily PnL (what Portfolio needs)
pitwall alphas sync --set unsubmitted --since 2026-01-01 --min-sharpe 1   # the rest, only what you will use
pitwall alphas list --sort sharpe --limit 10
pitwall alphas pnl --limit 50     # 8. daily PnL for your 50 newest alphas (API calls, never simulations)
pitwall alphas integrity <ALPHA_ID>
pitwall alphas correlated <ALPHA_ID> --scope submitted
```

Then check that the session **survives restarts**, which is the property the keychain exists for:

```bash
exit                               # close the terminal, open a new one
pitwall status                     # still signed in, no prompt
pitwall-app                        # opens straight to Home, no sign-in screen
```

Log out of your desktop and back in, then repeat both commands. Do the same after a reboot.

**When reporting a problem, include:**

1. The output of `pitwall doctor`. Its session line contains your email and BRAIN user id, so redact them if you like.
2. `~/.local/share/pitwall/probe-report.json`. By design it contains no token, email, password, alpha ids or code. It records which endpoints exist, the shapes of their responses, rate-limit headers, and how PnL record sets behave on your account. That is what the remaining BRAIN-specific work is checked against. Read it before you send it.
3. The output of `pitwall alphas pnl --limit 50`, whatever it says. Especially "not ready", "unavailable" or "rate limited" lines.
4. Whether the session survived the new terminal, a re-login and a reboot.
5. For the desktop app on Linux: your WebKitGTK version (`pkg-config --modversion webkit2gtk-4.1`), your GPU (`lspci -k | grep -A3 -E 'VGA|3D'`), your desktop (`echo $XDG_CURRENT_DESKTOP`), and a screenshot if anything looks wrong.
