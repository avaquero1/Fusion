<!-- Paste this into the GitHub Release description for v1.1.0. -->

## Fusion v1.1.0

A desktop chat app for talking to multiple LLMs at once. Turn **Fuse** on and
a message gets drafted in parallel by every model in your panel, compared by
a judge, and rewritten as one final reply by a synthesizer — with every draft
and the judge's comparison one click away under **run details**.

### Highlights

- **Two NVIDIA slots instead of two fixed models.** Kimi K2.6 and GLM-5.2
  were both retired from build.nvidia.com; rather than chase the catalog,
  the two NVIDIA workers are now **NVIDIA slot 1** and **NVIDIA slot 2**.
  Pick each slot's model from the live list your key can see (defaults:
  `moonshotai/kimi-k3` and `deepseek-ai/deepseek-v4-pro-0813`) and swap it
  whenever NVIDIA changes the line-up. Existing configurations and run
  history carry over unchanged.
- **Nothing is saved until the reply lands.** A turn — your message, the
  reply and the fusion-run record — is committed in one transaction after
  the provider succeeds. Errors and cancels leave the conversation exactly
  as it was, and switching away mid-reply and back re-shows the pending
  message.
- **More robust streaming.** Stalled streams time out after 60 s, replies
  are capped at 1 MB, Stop works while a request is still connecting, and a
  UTF-8 character split across network chunks is no longer corrupted.
  NVIDIA's reasoning models get a 32 768-token budget so a long think no
  longer surfaces as an empty response.
- **Clearer Settings.** Errors from saving keys or the configuration show
  inline, Save shows "Saving…" and is disabled while the panel is empty, and
  each NVIDIA slot is labelled with the model currently filling it. Invalid
  configurations are rejected with a specific message.
- **Quieter CLI workers.** Claude Code and Codex calls no longer flash a
  console window and clean up their scratch directory after every call.
- **Hardening.** Stricter Content Security Policy, allowlisted markdown
  output with safe link handling, input limits on messages and secrets, and
  explicit store errors where the previous version could silently do
  nothing.

The full list is in [`CHANGELOG.md`](../CHANGELOG.md).

### Install

Download `Fusion_1.1.0_x64-setup.exe` below and, if you want to verify it,
`Fusion_1.1.0_x64-setup.exe.sha256` next to it:

```powershell
Get-FileHash .\Fusion_1.1.0_x64-setup.exe -Algorithm SHA256
```

- Windows 10 version 1803 or newer, or Windows 11, 64-bit (x64).
- Installs for the current user only — no administrator rights, no UAC
  prompt. The WebView2 runtime is installed automatically if it is missing.
- The build is not code-signed, so Microsoft Defender SmartScreen shows
  "Windows protected your PC" the first time you run the installer. Click
  **More info → Run anyway**, or check the SHA-256 first. See
  [`INSTALL.md`](../INSTALL.md) for silent-install flags and everything
  else.

Bring your own API keys or CLI sign-ins for whichever models you want to
use — the README explains what each worker needs, and the setup wizard walks
you through it on first launch.

### Upgrading from 1.0.0

Run the new installer over the existing installation. Conversations,
projects, settings and saved keys are kept: they live outside the
installation folder and in the Windows Credential Manager. Your saved
NVIDIA models are kept too; if one has since been retired, Settings → Models
shows the live list to pick a replacement from.

### License

PolyForm Noncommercial 1.0.0 — free for personal, research and other
noncommercial use; commercial use requires a separate license from the
author. See `LICENSE` in the repository for the full terms.
