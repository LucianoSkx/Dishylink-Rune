# <img src="docs/logo.svg" alt="" width="34" height="34" align="top"> Dishylink-Rune

[![Downloads](https://img.shields.io/github/downloads/LucianoSkx/Dishylink-Rune/total.svg)](https://github.com/LucianoSkx/Dishylink-Rune/releases)
[![License](https://img.shields.io/badge/license-MIT-green.svg)](LICENSE)

An open-source Starlink Linux desktop app to monitor the performance
and health of your Starlink.

`Dishylink-Rune` is a Linux-only fork of [DaveyHert/dishylink](https://github.com/DaveyHert/dishylink),
built with Tauri instead of Electron.

<p align="center">
  <img src="docs/dashboard.png" alt="The Dishylink dashboard on Linux: download, upload, latency, power draw, ping success and sky-obstruction tiles above live throughput, latency and power charts, with the 3D obstruction dome and an events and outages log alongside." width="900">
</p>

It reads your dish and router directly over your local network, so it keeps
working during an outage — which is exactly when you want to see what happened.
No account, no cloud, no telemetry: everything it records is written to your own
machine and stays there. Connecting a Starlink account is optional. It adds
your plan and billing figures and enables supported router controls such as
pausing connected devices. Your session remains stored locally and is sent
only to Starlink.

## <img src="docs/platforms/download.svg" alt="" width="22" height="22" align="top"> Download

| Platform  | Format        | Architecture |                                                                             |
| :-------- | :------------ | :----------- | :-------------------------------------------------------------------------: |
| **Linux** | `AppImage`    | `x86_64`     | [<img src="docs/platforms/download.svg" alt="Download" width="16">][latest] |
| **Linux** | `Pacote Arch` | `x86_64`     | [<img src="docs/platforms/download.svg" alt="Download" width="16">][latest] |

[latest]: https://github.com/LucianoSkx/Dishylink-Rune/releases/latest

On Linux, take the AppImage (x86_64 or aarch64, depending on your machine). On Arch-based systems, install the Arch package instead:

```bash
sudo pacman -U dishylink-rune-*.pkg.tar.zst
```

Or build it from `packaging/arch/PKGBUILD` with `makepkg -si` in that directory.

## Features

### What it shows

- **Stat tiles**: live downlink and uplink, pop-ping latency, power draw in watts,
  60-second ping-success rate and sky-obstruction fraction. Each carries a
  sparkline and opens into a detail panel.
- **Throughput chart**: download and upload across 15m, 1h and 6h windows on the
  dashboard, or by day, week and month from recorded history rather than only what
  the current tab has seen.
- **Latency chart**: bucketed by _max_, so spikes survive downsampling instead of
  averaging away. Outages are drawn as red bands.
- **Energy and power chart**: what the dish actually draws over time, with kWh
  totals by day, week and month, and honest gaps wherever recording stopped.
- **Sky obstruction map**: the dish's 123×123 SNR grid drawn as a polar sky dome,
  with obstructed cells escalating through a status palette.
- **Obstruction time-lapse**: scrub back through hourly snapshots of the sky
  survey, with LIVE as the last stop.
- **Sky view**: a full-viewport scene of the dome, your dish, and the satellite
  constellation passing overhead. Click any satellite for its pass details.
- **Alignment dials**: rotation and tilt against the desired azimuth and elevation
  band, ported from the dish's own web app.
- **Data usage**: self-measured download and upload volume by day, week and month,
  plus **per-device usage** for the billing month taken from the router's own
  per-client counters. Name your devices and see vendor, device type and last-seen
  times.
- **Network**: router radio temperatures, the client list, per-client throughput
  and the router's own event log.
- **Event logs**: outages, thermal events, and a terminal panel covering firmware,
  GPS, alignment, mesh routers and alerts.
- **Speed test and alerts**: on-demand speed tests, alerts graded by severity with
  an in-app bell, and light, dark or system instrument themes.
- **Cloud account tab** (optional, opt-in): your Starlink plan, billing cycles and
  authoritative monthly data usage, plus the authenticated controls your router
  supports.

### What it controls

Monitoring is only half of it. Most settings write to the dish or router over
the same LAN API; controls that current firmware rejects locally are identified
below as requiring an optional Starlink account connection:

- **Snow melt**: automatic, always on, or off.
- **Sleep schedule**: power the dish down for a set number of hours each day.
- **Software updates**: pick the reboot window, or defer updates for 3 days.
- **Maintenance**: reboot the dish, reset the learned obstruction map, and
  stow/unstow motorized kits.
- **Router**: mesh node trust, firmware and country, and a router reboot.
- **WiFi networks**: rename a network, change its password or its subnet, add a
  network, or remove one you added. The router never reveals saved passwords, so
  every save asks for the current password of each network it keeps. Needs a
  connected account.
- **Router address**: point Dishylink at a router that isn't on the default
  address.
- **Custom DNS**: point the router at your own resolvers.
- **Bypass mode**: put the router into bridge mode for your own networking gear.
- **Connected devices**: pause or unpause another device while it is connected.
  Available in the desktop app,
  this control requires an optional Starlink account sign-in: Dishylink reads the
  router configuration locally, prepares the smallest accepted client update on
  the trusted host, and sends it only to Starlink's authenticated device endpoint.
  The device running Dishylink cannot pause itself, which is what **Your device on
  this network** in app settings pins down. The desktop app also reads the
  computer's own LAN addresses to recognise itself.
- **Copy debug data**: diagnostics + status + config as JSON, for bug reports.

Content filtering is deliberately _not_ exposed: a bad write there can take the
WiFi down until a physical reset.

### Network rules

Meter any device on your network and pause it automatically when it goes over.

- **Three kinds of limit**: a data allowance, a schedule that pauses by the clock,
  or a countdown that runs for a set stretch of time.
- **One device or a group**: meter a device on its own, or group several together.
  A group can either pool its allowance, so members spend from one shared budget
  and run out together, or give each member the full allowance to spend
  independently.
- **One list for everything**: every rule on the network appears in one place,
  whether you wrote it there or from a device's own card, each showing how much of
  its limit is left.
- Rules use the same account-connected pausing described above, including the
  protection that stops Dishylink pausing the device it is running on.

## Two ways to run it in dev

Dishylink-Rune ships as the Linux desktop app (Tauri) and the web
harness from one codebase. To run any of them from source:
them from source:

```bash
npm install

npm run dev              # web harness on localhost:5173
npm run dev:tauri       # Linux desktop app (Tauri)
```

Both read the real hardware, so you have to be on the Starlink LAN for
anything to appear. Tests and typechecks run anywhere.

They don't talk to each other or share a runtime: each independently polls the
dish/router and records its own history. Packaging:

```bash
npm run pack:linux:tauri # Linux build (Tauri: AppImage)
```

### Desktop app (Linux, Tauri)

- Lives in the system tray and **keeps recording after its window is
  closed**; closing the window hides it to the tray, and it quits only
  from the tray's Quit.
- **Automatic Starlink sign-in**: the login window captures the account
  session locally — nothing leaves the machine except to Starlink itself.
- Native OS notifications for alerts when the window isn't in front, throttled
  so a flapping link can't spam.

Dev workflow:

```bash
npm test                # vitest
npm run typecheck       # tsc -b
npm run lint            # eslint
```

Diagnostics:

```bash
node scripts/debug-decode.mjs <captured-body.bin>   # decode a captured response
node scripts/debug-browser.mjs                      # probe fetch path in headless Chrome
```
