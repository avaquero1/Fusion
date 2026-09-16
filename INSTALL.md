# Installing Fusion

Fusion is a Windows desktop app. It installs for the **current user only**, so
it never asks for administrator rights.

---

## 1. Requirements

| | |
|---|---|
| **Operating system** | Windows 10 version 1803 or newer, or Windows 11 |
| **Architecture** | 64-bit (x64). ARM64 machines run it under emulation |
| **Disk space** | ~60 MB |
| **Administrator rights** | Not required |
| **Internet** | Needed to talk to AI providers, and during installation if the WebView2 runtime is missing (see below) |

**WebView2 runtime.** Fusion draws its interface with Microsoft Edge WebView2.
It is part of Windows 11 and is present on the large majority of Windows 10
machines through Windows Update. The installer carries the official Microsoft
bootstrapper and installs the runtime silently if it is missing — that step,
and only that step, needs an internet connection. If the runtime is missing and
cannot be installed, Fusion shows a dialog with the download link rather than
failing silently.

**No Visual C++ redistributable needed.** Fusion links the C runtime
statically, so there is no "VCRUNTIME140.dll was not found" failure on a clean
Windows installation.

---

## 2. Install

1. Download `Fusion_1.1.0_x64-setup.exe`.
2. *(Recommended)* verify the download against the published checksum:

   ```powershell
   Get-FileHash .\Fusion_1.1.0_x64-setup.exe -Algorithm SHA256
   ```

   Compare the result with the contents of `Fusion_1.1.0_x64-setup.exe.sha256`.
3. Run the installer and follow the prompts. The last page offers a desktop
   shortcut; a Start Menu entry is always created.

### "Windows protected your PC"

Fusion is not code-signed yet, so Microsoft Defender SmartScreen shows a blue
full-screen warning the first time you run the installer:

> **Windows protected your PC**
> Microsoft Defender SmartScreen prevented an unrecognized app from starting.

This is a reputation warning, not a virus detection: it appears for any
installer that has not yet been downloaded by many people. To continue, click
**More info**, then **Run anyway**. If you would rather not, verify the SHA-256
checksum first (step 2 above) — that proves the file is exactly the one that
was published.

---

## 3. What gets installed, and where

| Item | Location |
|---|---|
| Application files | `%LOCALAPPDATA%\Fusion` |
| Start Menu shortcut | `Fusion` |
| Desktop shortcut | Optional, offered on the installer's final page |
| Uninstall entry | Settings → Apps → Installed apps → **Fusion** |
| Registry metadata | `HKEY_CURRENT_USER` (per-user install, no machine-wide changes) |

Your data is stored **outside** the installation folder, so upgrading or
reinstalling never touches it. See [Where your data lives](#5-where-your-data-lives).

---

## 4. Silent and managed installation

The installer is NSIS-based and accepts the standard flags:

| Flag | Effect |
|---|---|
| `/S` | Silent install — no interface, no prompts |
| `/P` | Passive install — progress bar only |
| `/NS` | Do not create Start Menu or desktop shortcuts (with `/S` or `/P`) |
| `/UPDATE` | Update an existing installation: skips the WebView2 step and shortcut creation |
| `/R` | Start Fusion when the installation finishes. Only honoured together with `/S` or `/P` |
| `/ARGS` | Arguments to pass to the app when using `/R` (same restriction) |
| `/D=<path>` | Installation directory. **Must be last, and must not be quoted** |

Examples:

```powershell
# Silent, default location
.\Fusion_1.1.0_x64-setup.exe /S

# Silent, no shortcuts, custom location (note: /D is last and unquoted)
.\Fusion_1.1.0_x64-setup.exe /S /NS /D=D:\Apps\Fusion

# Silent uninstall
& "$env:LOCALAPPDATA\Fusion\uninstall.exe" /S
```

Because this is a per-user installation, deploy it in a user context — a
per-machine push via SYSTEM will install into the SYSTEM profile. Registry
metadata is written under `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall`.

---

## 5. Where your data lives

| What | Where | Removed by uninstall? |
|---|---|---|
| Conversations, projects, settings (SQLite) | `%APPDATA%\app.fusion.chat\fusion.db` | Only if you tick **Delete the application data** |
| WebView2 cache | `%LOCALAPPDATA%\app.fusion.chat` | Only if you tick **Delete the application data** |
| **API keys** | Windows **Credential Manager**, service name `fusion-app` | **No — never automatically** |

API keys are stored with the Windows Credential Manager (the same vault
Windows uses for saved network and browser credentials), encrypted per user
account. They are never written to a file inside the app, never placed in the
database, and never sent anywhere except the provider they belong to.

**To remove your saved keys**, either:

- open Fusion → Settings (gear icon) → **Help & data** → **Remove all keys**, or
- open Control Panel → Credential Manager → Windows Credentials, and delete the
  entries whose name contains `fusion-app`.

---

## 6. Upgrading

Run the newer installer. It replaces the application in place and keeps every
conversation, project, setting and saved key, because all of that lives outside
the installation folder. Downgrading to an older version is blocked by the
installer.

---

## 7. Uninstalling

Settings → Apps → Installed apps → **Fusion** → Uninstall.

The uninstaller offers a **Delete the application data** checkbox:

- **Leave it unticked** to keep your conversations for a future reinstall.
- **Tick it** to delete `%APPDATA%\app.fusion.chat` and
  `%LOCALAPPDATA%\app.fusion.chat`.

Either way, saved API keys remain in the Windows Credential Manager. Remove
them with the in-app button before uninstalling, or manually via Credential
Manager afterwards (section 5).

---

## 8. First run

Fusion opens a short setup wizard:

1. **Welcome** — what the app does.
2. **Connect** — paste an API key for any provider you have. Each key is
   verified with a real request before it counts as connected, and a link
   button opens the provider's key page in your browser. Claude and Codex are
   detected automatically if you are already signed in to their command-line
   tools.
3. **Ready** — a summary of what is connected.

You can press **Skip for now** at any point. Fusion opens normally without
credentials: anything that needs a key is visibly disabled and labelled, with
an **Open Settings** button next to the explanation, and nothing needs
reinstalling once you add a key.

A guided tour of the interface runs after the wizard. It can be skipped at any
time and replayed later from **Settings → Help & data → Replay tutorial**.

---

## 9. Troubleshooting

**Nothing happens when I launch Fusion.**
Fusion reports startup failures in a dialog box. If you see one mentioning
WebView2, install the runtime from
<https://developer.microsoft.com/microsoft-edge/webview2/> and start Fusion
again.

**"a reply is already in progress for this conversation"**
Each conversation runs one reply at a time. Press **Stop** to cancel it.

**A model says it is not connected.**
Settings → Connections shows the state of every provider and a **Test** button
that makes a real request. The status dot turns green only after a successful
test or a detected sign-in.

**Fusion is already running.**
Launching it a second time focuses the existing window — one copy at a time
keeps the local database consistent.
