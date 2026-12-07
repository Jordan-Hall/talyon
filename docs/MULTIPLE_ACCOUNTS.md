# Running more than one account

> Note (3 October 2026): this describes the old one-terminal-per-account layout built around the MT5 bridge, which is retired. It stays here only because `deploy/run_mobile_stack.ps1` still points to it. Native MT5 and the web terminal log in with account, password and server alone, so no terminal per account is needed. Current status is in [REQUIREMENTS.md](REQUIREMENTS.md).

One account is one MT5 terminal. That is not our choice — the MetaTrader5 API
attaches to a *running terminal*, and a terminal is logged into exactly one
account. So the whole chain is one-to-one:

```
account  ──  MT5 terminal  ──  bridge  ──  gd-cored  ──  the app
```

Adding an account means adding a terminal, a bridge and an engine. Nothing is
shared between them, which is the point: a mistake on one account cannot reach
another, each has its own lease, its own ledger and its own daily loss cap.

## In the app

**More ▸ Engine ▸ Accounts**, and it works the way MT5 does: add an account with
its login, server and password, and pressing **Use** logs the shared terminal
into it. One terminal, as many accounts as you like, switched on demand. You do
not add an engine per account and you do not type a URL or a token.

Switching always goes through. If the engine is **armed**, the app disarms it
first and leaves it disarmed: changing which account the next order hits is not
something to do with automation running, but it is not a reason to refuse the
switch either. Arm again when the new account is the one you meant.

The bridge itself has no such guard — it has no view of the engine's lease, so
anything holding the bridge token can re-point the terminal. Treat that token as
what it is: the keys to the account.

When the login changes, the engine notices and drops everything that belonged to
the old account: risk reservations, in-flight command ids and the daily-target
latch, whose starting equity was that account's. Positions, orders and balance
are re-read from the broker, as always.

What stays with the **engine** rather than the account: drawings, strategies and
rules. One terminal is one workspace, the same way MT5 keeps one set of chart
templates however many accounts you log into. If you want them separate, give
that account its own stack (below).

Credentials are held in EncryptedSharedPreferences on the phone, the same store
as the engine token.

### Running two accounts at the same time

Switching means one account is live at a time. To have two running *together* —
both being managed, both streaming — they need separate terminals, and so
separate bridges and engines. That is the stack below, and an account with its
own engine URL still works exactly as it always did; the two shapes coexist.

## On the desk

`deploy\run_mobile_stack.ps1 -Account <name>` runs one stack. With no `-Account`
it uses `harness.env` and the default ports; with one it reads
`harness.<name>.env` and its own ports, so the stacks cannot collide.

```powershell
# the account you already have
powershell -File deploy\run_mobile_stack.ps1

# a second one, its own terminal, its own ports
powershell -File deploy\run_mobile_stack.ps1 -Account live
```

Each `harness.<name>.env` needs:

```
MT5_ACCOUNT=...
MT5_SERVER=...
MT5_PASSWORD=...
MT5_PATH=C:\path\to\that\terminal\terminal64.exe
MOBILE_BRIDGE_PORT=8712
MOBILE_CORE_PORT=8801
```

Ports must differ between accounts; the script refuses to start if the port is
already listening, rather than quietly attaching to the wrong stack.

## Two terminals on one machine

MetaTrader will not run the same installation twice. Give the second account its
own installation directory (copy the folder, or install again to a new path) and
point `MT5_PATH` at it. Each terminal keeps its own login, charts and history.

Both terminals must stay logged in and running: the bridge attaches to a live
terminal, it does not start a session of its own.

## What is shared, and what is not

| Shared | Per account |
|---|---|
| The app on your phone | Engine, bridge, terminal |
| The APK published for updates | Ledger, lease, drawings, strategies, rules |
| Your Tailscale network | Idempotency, daily loss caps, markup cache |

Drawings and strategies live in the engine's own database, so a line drawn on
one account is not on the other. That is deliberate: they are different
accounts, often different sizes and different rules.

---

## The Linux VPS (203.0.113.10)

Verified on Ubuntu 26.04, x86_64, Wine 10.0:

| Piece | State |
|---|---|
| Wine, Xvfb, Rust | installed |
| MetaTrader 5 terminal | installed and **running** under Wine, full GUI |
| Windows Python 3.12 in the prefix | installed |
| `numpy` + `MetaTrader5` + `fastapi` | import cleanly (`numpy 1.26.4`, `MetaTrader5 5.0.6180`) |
| Terminal logged in to Vantage | **not yet** — see below |

Two things worth keeping:

- **numpy must be pinned to 1.26.4.** numpy 2.x calls `ucrtbase.crealf`, which Wine
  does not implement, and the interpreter aborts on `import numpy`. No amount of
  `winetricks vcrun*` fixes it: `crealf` lives in the Universal CRT, not the VC++
  redistributable.
- **`accounts.dat` does not transfer** between installations — it is encrypted per
  install. `servers.dat` does, and is what lets a fresh terminal resolve a broker
  name.

### Where it is blocked

The terminal accepts the credentials — the login dialog saves them, `accounts.dat`
and `servers.dat` are rewritten — and then never opens a connection to the broker.
No socket, no `Network` line in the journal, no error. What has been ruled out:

| Suspected | Verdict |
|---|---|
| Wine networking | fine — Windows Python in the prefix opens IPv4 and IPv6 sockets |
| VPS outbound | fine — IPv4 and IPv6 both reach the internet |
| A wrong password | no — the dialog saved, and a bad password reports a failure instead |
| `dnsperf.dat` | a real fault, now fixed: a stale cache stalled *all* terminal networking. Deleting `Config/dnsperf.dat` brought the MetaQuotes side back (Market, Signals and VPS indicators come alive). It did not make the broker connect. |

What is left is the terminal itself. This is the **generic MetaQuotes build**, which
resolves broker access servers through the MetaQuotes directory; the laptop runs the
**Vantage-branded** terminal, which ships Vantage's own address list. That is the
remaining difference, so the next thing to try is installing Vantage's own MT5
installer into the prefix rather than the generic one.

Until then the VPS is not a usable account. The laptop stack is unaffected.

Useful while working on it: the terminal runs portable, so its data directory is
`C:\Program Files\MetaTrader 5` — journal in `logs\`, config in `Config\`, not the
Roaming directory.

### Once it does connect

```bash
sudo systemctl enable --now mt5 mt5-bridge gd-cored
```

and the phone can use the VPS the same way it uses the laptop.
