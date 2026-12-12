# TheNetMonitor

A small, modern network monitor for Windows: internet speed on the taskbar, per-app usage, LAN traffic, history, daily/monthly reports and a data plan with alerts.

> উইন্ডোজের জন্য ছোট, আধুনিক নেটওয়ার্ক মনিটর — টাস্কবারে ইন্টারনেট স্পিড, অ্যাপ-ভিত্তিক ব্যবহার, LAN ট্রাফিক, ইতিহাস, দিন/মাস ভিত্তিক রিপোর্ট আর ডেটা প্ল্যান অ্যালার্ট। বাংলা বিবরণ নিচে আছে।

- Installer: **~3 MB** · app 8.7 MB · service 3.4 MB · no extra runtime (uses WebView2, built into Windows 10/11)
- Background service uses **~12 MB** of memory
- Built with **Rust** + **Tauri 2** + **Svelte 5**

## Features

| | |
|---|---|
| **Taskbar widget** | Download and upload speed next to the clock, with an optional mini graph (area or bars, together or as two graphs). Translucent, draggable, can let clicks pass through, hides during full-screen games and videos. Hover for this month's usage and the apps online right now. |
| **Internet only** | File copies to other computers at home don't count. They are shown separately on the **LAN** page. |
| **Apps** | Each app's current internet speed, updated every second. |
| **Adapters** | Wi-Fi, Ethernet, mobile and VPN adapters with their own speeds. |
| **Totals & history** | Each app's usage for any hour, day or month. |
| **Reports** | Daily, monthly and custom-range reports **inside the app** (totals, chart, hour-by-hour or day-by-day breakdown, per app), with **Export Excel / Export PDF**. Reports can also be written automatically every day, week or month, and emailed. |
| **Data plan** | For hotspots and satellite plans: warns when you're on track to go over, at a chosen percentage and at the limit. Can email you, cut off the internet (the home network keeps working) or shut down the computer. |
| **Privacy** | All data stays on the computer (`C:\ProgramData\TheNetMonitor`). Nothing is sent anywhere. |
| **Reliable auto-start** | The capture service is a Windows service that starts with Windows and restarts itself if it ever stops. The app starts at sign-in without needing administrator rights, and re-checks its own path every time. |

## How it works

```
┌──────────────────────────────┐      named pipe       ┌──────────────────────────────────┐
│ TheNetMonitor app (user)     │ ◄───────────────────► │ netmon-service (Windows service) │
│ • native taskbar widget      │   JSON, one per line  │ • ETW: per-app TCP/UDP bytes     │
│ • tray icon                  │                       │ • internet vs LAN classification │
│ • main window (Svelte)       │                       │ • SQLite history                 │
└──────────────────────────────┘                       │ • data plan, alerts, reports     │
                                                       └──────────────────────────────────┘
```

| Folder | What it contains |
|---|---|
| `crates/netmon-core` | Shared types, internet/LAN classification, adapter counters, Excel and PDF report writers, time helpers |
| `crates/netmon-service` | The Windows service: ETW capture, SQLite history, data plan, scheduled reports, email, pipe API |
| `app/src-tauri` | The desktop app: Direct2D taskbar widget and hover card, tray icon, service client |
| `app/src` | Main window UI (Svelte 5 + uPlot charts) |

**Internet or LAN?** For every packet the service looks at the other computer's address. Private ranges (10.x, 172.16–31.x, 192.168.x, link-local, IPv6 ULA) and addresses on the same subnet as this computer count as LAN. Everything else is internet.

## Install

Download `TheNetMonitor_x.y.z_x64-setup.exe` and run it. It installs the app and the background service (Windows asks for administrator approval once). Uninstalling removes both.

## Build from source

Requirements: Windows 10/11, [Rust](https://rustup.rs) (MSVC), Visual Studio C++ Build Tools, Node.js 20+.

```powershell
# 1. Build the service once (the app bundles it)
cargo build --release -p netmon-service

# 2. Run the app in development mode
cd app
npm install
npx tauri dev
```

Per-app tracking needs the service. From an administrator terminal:

```powershell
target\release\netmon-service.exe install    # install and start
target\release\netmon-service.exe console    # or run it in the console (Enter stops it)
target\release\netmon-service.exe uninstall  # remove
```

Build the installer:

```powershell
cargo build --release -p netmon-service
cd app
npx tauri build
# -> target\release\bundle\nsis\TheNetMonitor_<version>_x64-setup.exe
```

Run the tests:

```powershell
cargo test -p netmon-core
cd app; npx svelte-check
```

## Data and logs

| Path | Contents |
|---|---|
| `C:\ProgramData\TheNetMonitor\usage.db` | Usage history (SQLite) |
| `C:\ProgramData\TheNetMonitor\settings.json` | Data plan, email and report settings |
| `C:\ProgramData\TheNetMonitor\smtp.bin` | SMTP password, encrypted with Windows DPAPI (only the service can read it) |
| `C:\ProgramData\TheNetMonitor\service.log` | Service log |
| `%APPDATA%\TheNetMonitor\ui.json` | Widget and appearance settings |

## Known limits

- With a VPN some traffic can be counted twice: once inside the tunnel, once as the VPN program's encrypted traffic. Adapter totals are not affected.
- TCP/UDP payload bytes are counted (no packet headers), so totals are a few percent lower than what an ISP meters.
- "Cut off the internet" blocks public addresses with a Windows Firewall rule. Restore it from **Data plan → Restore internet**; it is also lifted automatically when the plan resets.

---

## বাংলায়

**TheNetMonitor** উইন্ডোজের জন্য একটা হালকা নেটওয়ার্ক মনিটর।

**যা যা করে:**

- **টাস্কবার উইজেট** — ঘড়ির পাশে ডাউনলোড/আপলোড স্পিড, চাইলে ছোট গ্রাফ (এরিয়া বা বার, একসাথে বা আলাদা)। স্বচ্ছ করা যায়, টেনে যেকোনো জায়গায় রাখা যায়, মাউস ক্লিক পার হয়ে নিচের অ্যাপে যেতে পারে, ফুল-স্ক্রিন গেম/ভিডিওতে লুকিয়ে যায়। মাউস রাখলে এই মাসের ব্যবহার আর এখন অনলাইনে থাকা অ্যাপ দেখায়।
- **শুধু ইন্টারনেট** — বাসার অন্য কম্পিউটারে ফাইল কপি গোনা হয় না, সেটা আলাদা **LAN** পেজে দেখায়।
- **অ্যাপ** — প্রতিটা অ্যাপের এই মুহূর্তের স্পিড।
- **অ্যাডাপ্টার** — Wi-Fi, Ethernet, মোবাইল, VPN আলাদাভাবে।
- **ইতিহাস** — যেকোনো ঘণ্টা, দিন বা মাসে কোন অ্যাপ কত ডেটা খরচ করেছে।
- **রিপোর্ট** — দিন ভিত্তিক, মাস ভিত্তিক বা নিজের পছন্দের সময়ের রিপোর্ট **অ্যাপেই দেখা যায়** (মোট, চার্ট, ঘণ্টা/দিন অনুযায়ী ভাগ, অ্যাপ অনুযায়ী)। সেখান থেকেই **Excel বা PDF-এ এক্সপোর্ট** করা যায়। চাইলে প্রতিদিন/সপ্তাহে/মাসে নিজে থেকে রিপোর্ট লিখে রাখে, ইমেইলও করে।
- **ডেটা প্ল্যান** — হটস্পট বা স্যাটেলাইট প্ল্যানে লিমিট পার হওয়ার আগেই সতর্ক করে। ইমেইল পাঠাতে পারে, ইন্টারনেট বন্ধ করে দিতে পারে (বাসার নেটওয়ার্ক চালু থাকে), বা কম্পিউটার বন্ধ করতে পারে।
- **প্রাইভেসি** — সব ডেটা আপনার কম্পিউটারেই থাকে, কোথাও পাঠানো হয় না।
- **নির্ভরযোগ্য অটো-স্টার্ট** — মাপার কাজটা উইন্ডোজ সার্ভিস হিসেবে চলে, উইন্ডোজের সাথে চালু হয় আর বন্ধ হয়ে গেলে নিজে আবার চালু হয়। অ্যাপটার অ্যাডমিন অধিকার লাগে না, তাই লগইনে উইন্ডোজ কখনো আটকায় না।

**ইনস্টল:** `TheNetMonitor_x.y.z_x64-setup.exe` চালান। অ্যাপ আর সার্ভিস দুটোই ইনস্টল হবে (উইন্ডোজ একবার অ্যাডমিন অনুমতি চাইবে)।

**নিজে বিল্ড করতে:** উপরের "Build from source" অংশ দেখুন।

## License

MIT
