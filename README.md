# Win Sweep Buddy

**Mark 1.0.0** — a safe, dark green/cyan Windows 11 cleaner, crafted by **Muhammad Nabin**.
Built with **Tauri 2 + Rust + TypeScript**: small native exe, fast reliable cleaning. The UI in `index.html` is the approved Space design ported literally (100% same-to-same — same CSS, markup and script); `src/App.tsx` only bridges it to the Rust backend with real data.

![Platform](https://img.shields.io/badge/platform-Windows%2011-22D3EE)
![Version](https://img.shields.io/badge/version-Mark%201.0.0-2DFFA8)
![Licence](https://img.shields.io/badge/licence-Free%20to%20use-0A2420)

## Download

Grab **Setup** (installer) or **Portable** (single exe, no install) from
[Releases](https://github.com/muhammadnabin/WinSweepBuddy/releases).

## What it does

- **Dashboard** — animated PC Health Score, junk found with a circular
  **SCAN NOW** orb, real RAM usage, and every drive with its own
  Healthy/Warning status, used percentage and free space.
- **Quick Clean** — Recycle Bin (off by default), Temporary Files
  (`temp`, `%temp%`, `prefetch` included safely), Browser Cache,
  Thumbnail Cache, System Logs & Reports, Privacy Traces.
- **Deep Scan** — Windows Update Cache, Previous Windows (`Windows.old`,
  Careful, off by default — first click turns the button into a red Confirm Delete), Crash Dumps, DirectX Shader Cache,
  Delivery Optimization, RAM / Standby Memory.
- **Large Files & Duplicate Files** — scans every folder on every fixed
  and removable drive (protected Windows/system folders and links are
  skipped), manual review only, click any row to open its Explorer
  location. Includes an Empty Folders & Old Installers finder (Scan for
  Leftovers scans every drive too: empty folders and installer files
  untouched 6+ months). Nothing is ever auto-deleted here.
- **Settings** — auto sweep reminder at 2 GB of junk (Windows
  notification even while hidden in the tray), Start with Windows
  (hidden in the tray, toggleable), Daily/Weekly scheduled clean
  (Sun–Sat, analog clock picker, missed runs catch up) that runs the
  Quick/Deep toggles you selected (Windows.old always needs the in-app
  Careful confirm, never a silent scheduled delete), activity log, sound effects with speaker on/off.
- **System tray** — minus hides to the tray and keeps running in the
  background; tray click/Open restores, cross/Quit fully exits.

## Safety first

- Whitelist-only cleaning paths — personal files are never touched,
  links/junctions are never followed.
- Browser cleaning is **cache only**: never cookies, logins or passwords,
  so you are never logged out. Installed browsers are auto-detected and
  each can be toggled separately.
- Locked/in-use files are skipped and honestly reported
  (Freed vs Skipped), never counted as freed. Cleaning can be cancelled.
- Prefetch cleaning only removes `.pf` files older than 7 days.
- Privacy Traces removes Recent/search history and unpinned Quick
  Access shortcuts — pinned items and original files stay, no
  clipboard history. It also hides Explorer Recent / Frequent /
  account-based Activity rows (OneDrive/Graph rows such as Clipchamp
  "edited this"), which deleting shortcuts alone cannot remove;
  re-enable any time in Folder Options → Privacy. Cleaning from Deep
  Scan clears Recent too while the Privacy toggle is on.
- RAM clean releases standby memory only; apps stay open. Released RAM
  is reported separately and never counted as disk space freed.
- A redirected TEMP/TMP variable is honoured only if it really points
  at a temp folder, so personal folders can never become a clean target.
- No registry cleaner, no fake speed/RAM booster claims.

## Look & feel

Dark-only green/cyan theme, readable pixel fonts, dotted-pixel
minimize/close buttons (only those two — no maximize), draggable top bar,
fully responsive fixed-height window — Dashboard, Quick Clean,
Deep Scan and Settings never scroll.

Settings and log live in `%LOCALAPPDATA%\WinSweepBuddy\`
(`settings.json`, `logs\winsweep.log`).

## Build from source

Windows 11 + Node 20 + Rust stable:

```powershell
npm ci
npm run tauri build
```

Binary assets (logo, fonts, icon) are stored as `.b64` text and decoded
by CI before building; decode them the same way for a local build.

## Licence

Free to use · © 2026 Muhammad Nabin · All rights reserved.
See [LICENSE](LICENSE) — or click the licence line in Settings →
About to download the licence file. You may use this software free of charge, but
you may not claim credit, redistribute, modify or reverse engineer it.

**Crafted by Muhammad Nabin**
