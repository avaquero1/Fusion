# Release checklist

Everything that must be true before a Fusion build is published, and how each
item is proved. Most of it is automated by two scripts:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build-release.ps1   # build + verify + checksum
powershell -ExecutionPolicy Bypass -File scripts\verify-clean.ps1    # verification alone
```

`build-release.ps1` refuses to report success if `verify-clean.ps1` fails.

---

## 1. Sanitization — no personal or developer data ships

Automated by `scripts/verify-clean.ps1`. It derives the identity to hunt for
from the **build machine at runtime** (`%USERNAME%`, `%USERPROFILE%`, the repo
path, `%COMPUTERNAME%`), so it holds no personal data itself, works for any
contributor, and scans itself like every other file.

| # | Check | How it is proved |
|---|---|---|
| 1.1 | No developer names, usernames, home directories, machine names, or email addresses in source | Regex + literal scan of every tracked file (`[A-Za-z]:\Users\…`, `/home/…`, email pattern, plus the live machine's identity, plus the names passed with `-Names`). Bare names are checked everywhere except `LICENSE` (see below) |
| 1.2 | No API keys, OAuth tokens, session tokens or private keys in source | Pattern scan for Anthropic (`sk-ant-api…`, `sk-ant-oat…`), NVIDIA (`nvapi-…`), JWTs, AWS, GitHub tokens, PEM private keys |
| 1.3 | No `.env`, credential files, local databases, certificates, logs, crash dumps, or PDBs anywhere in the tree | Filename scan (`.env`, `auth.json`, `credentials.json`, `*.db`, `*.db-wal`, `*.db-shm`, `*.sqlite`, `*.pem`, `*.pfx`, `*.p12`, `*.log`, `*.stackdump`, `*.pdb`) |
| 1.4 | Built frontend has no sourcemaps and no absolute paths | Scan of `dist/` for `*.map`, `sourceMappingURL`, and machine paths |
| 1.5 | The license text is not embedded in the installer | `src-tauri/tauri.conf.json` must not contain `"licenseFile"` (see below) |
| 1.6 | **The shipped .exe and installer contain no developer identity** | Raw byte scan of the binaries in ASCII *and* UTF-16, including any copies under `release\` |
| 1.7 | The .exe does not require the Visual C++ redistributable | Import table must not mention `VCRUNTIME140` |

### The one file that may carry the author's name

`LICENSE` (PolyForm Noncommercial 1.0.0) carries the licensor's name in its
`Required Notice:` line — the license itself requires that line to travel with
every copy of the code, so it is the **only** file in the repository allowed
to contain the author's name. `verify-clean.ps1` therefore exempts exactly one
file — `LICENSE` at the repository root — from the bare-name check (1.1). The
identity-shape and strong-literal scans still run against it, so a home path
or an e-mail address pasted into the license would still fail.

That exemption must not leak into the installer: `bundle.licenseFile` in
`src-tauri/tauri.conf.json` must stay **unset**, otherwise NSIS embeds the
license text — name included — in `Fusion_<version>_x64-setup.exe`. Check 1.5
fails the build if the key appears.

The scanner learns the Windows account name from the environment, but it
cannot know the licensor's surname or a public handle. Pass them on the
command line every time:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build-release.ps1 -Names 'Surname','handle'
```

They are forwarded to `verify-clean.ps1 -Names`, checked with the same
word-boundary rule (LICENSE excepted), and never written into the repository.
A release built without `-Names` has not been checked for them.

### Why 1.6 needs the build script

A normal `cargo build --release` **embeds the building machine's absolute
paths in the executable**, and `strip = true` + `lto = true` do not remove
them: Rust records panic locations as source paths, including dependency paths
under `%USERPROFILE%\.cargo\registry`. This was verified on this project's own
binary — the developer's Windows username was present in a stripped release
build.

Cargo's `trim-paths` profile option would fix it but is not stable in the
pinned toolchain, so `scripts/build-release.ps1` passes
`--remap-path-prefix` for the cargo home, the rustup home, the repo, and the
repo's parent, rewriting them to `/cargo`, `/rustup`, `/fusion` and `/src`.

It sets **`CARGO_ENCODED_RUSTFLAGS`**, not `RUSTFLAGS`: the plain variable is
split on whitespace, so a build path containing a space would be torn into
fragments and silently produce a leaky binary.

> **Do not publish a build produced by a bare `npm run tauri build`.**
> Check 1.6 exists to catch exactly that mistake.

### Scope of the automated scan

`verify-clean.ps1` scans the whole repository — the app is the repository
root — skipping only `node_modules/`, `target/`, `dist/`, `release/`, `.git/`
and `src-tauri/gen/` in the text passes. The binary scan covers
`target\release\fusion.exe`, every `.exe`/`.msi` under
`target\release\bundle\`, and any `.exe` staged under `release\` for
publishing (that folder holds compressed binaries, so it is byte-scanned, not
text-scanned).

It does not look inside `.git\`. Commit metadata is covered by the manual
item below.

### Manual sanitization items

- [ ] `git status` is clean and `.gitignore` covers `node_modules/`, `dist/`,
      `target/`, `src-tauri/gen/`, `release/`, `*.stackdump`, `*.log`.
- [ ] **The commit identity is neutral.** A developer machine's global git
      config usually carries a personal name and e-mail, and every commit,
      tag and GitHub contributor entry would publish them. Before the first
      commit in the publishing clone set `git config user.name Fusion` and
      `git config user.email` to an address nobody can ever claim — `noreply`
      at `fusion.invalid` (the `.invalid` top-level domain is reserved and can
      never be registered, so no GitHub account can attach itself to the
      commits). Confirm with `git log --format='%an <%ae>' | sort -u` that
      only that identity appears. (This checklist spells the address out in
      words on purpose: the scanner rejects anything shaped like an e-mail
      address, itself included.)
- [ ] Stale build artifacts from earlier identities are gone. Old
      `target/` directories can contain a previous bundle identifier and
      `CompanyName` in generated `resource.rc` files. They are gitignored, but
      delete them before archiving or zipping the folder:
      `Remove-Item -Recurse -Force target`
- [ ] `release\` holds only the current installer and its `.sha256` (it is
      gitignored; published artifacts are attached to the GitHub release, not
      committed).
- [ ] The bundle identifier in `src-tauri/tauri.conf.json` is neutral
      (`app.fusion.chat`) and `bundle.publisher` is the name you want in
      Add/Remove Programs.
- [ ] No screenshots, sample databases, or scratch notes were added to the repo.

---

## 2. Build integrity

- [ ] `cargo test --workspace` — all green.
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` — no warnings.
- [ ] `cargo fmt --all -- --check` — clean.
- [ ] `npm run typecheck` and `npm run build` — TypeScript strict mode passes.
- [ ] `npm audit --audit-level=high` — clean (CI runs it too).
- [ ] Version matches (`1.1.0`) in `src-tauri/tauri.conf.json`,
      `package.json`, `src-tauri/Cargo.toml` and every `crates/*/Cargo.toml`.
      The value in `tauri.conf.json` is what Add/Remove Programs displays.
- [ ] `CHANGELOG.md` has a dated section for the version and
      `docs/release-notes-<version>.md` exists.

---

## 3. Installer configuration

- [ ] `installMode` is `currentUser` — no UAC prompt, installs to
      `%LOCALAPPDATA%\Fusion`, metadata under `HKCU`.
- [ ] `webviewInstallMode` is `embedBootstrapper` — the Microsoft WebView2
      bootstrapper ships inside the installer instead of being downloaded as a
      separate step.
- [ ] Bundle metadata present: `publisher`, `copyright`, `category`,
      `shortDescription`, `longDescription`, `icon`.
- [ ] Only keys that exist in the schema are used. `bundle.windows.nsis`
      accepts exactly: `template`, `headerImage`, `sidebarImage`,
      `installerIcon`, `uninstallerIcon`, `uninstallerHeaderImage`,
      `installMode`, `languages`, `customLanguageFiles`,
      `displayLanguageSelector`, `compression`, `startMenuFolder`,
      `installerHooks`, `minimumWebview2Version` — unknown keys are a hard
      build error.

---

## 4. Quality assurance

Ideally run on a clean Windows VM with no Rust, no Node, and no VC++
redistributable.

**Verified on the build machine for 1.1.0:** the automated gate —
`scripts\build-release.ps1` (frontend build, NSIS bundle with remapped paths,
`verify-clean.ps1` with all checks passing, SHA-256 checksum) plus
`cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D
warnings`, `cargo fmt --all -- --check`, `npm run typecheck && npm run
build`, `npm audit --audit-level=high`, and a launch of the release
`fusion.exe` (window opens, WebView2 starts). The 1.0.0 pass also covered, on the build machine, 4.1 install without
UAC, 4.2 the wizard and **Skip for now**, 4.3 the tour, 4.8 single instance,
4.9/4.10 uninstall with and without data, 4.11 credentials surviving uninstall,
and 4.13 silent install; those paths are unchanged in 1.1.0.

**Still to do on a clean VM for 1.1.0:** 4.5/4.6 adding a good and a bad
credential after installation, 4.7 a real streamed reply — including **Stop**
during the connect phase and after the first delta, and confirming that an
error or cancel leaves no user message behind after a reload — 4.12
upgrade-in-place over 1.0.0 (conversations, keys and a saved NVIDIA model
survive; a retired model shows the reworded "unavailable to your key" hint),
4.14 the missing-WebView2 dialog, and 4.15 the NVIDIA slot labels and live
model lists in Settings.

| # | Test | Expected |
|---|---|---|
| 4.1 | Install on a clean machine | No UAC prompt; completes without errors; Start Menu entry appears |
| 4.2 | First launch, **no credentials at all** | Setup wizard appears; **Skip for now** works; app opens; composer Send is disabled with a banner naming the missing provider and an **Open Settings** button |
| 4.3 | Guided tour | Runs after the wizard; Next/Back move; spotlight tracks the right elements; **Skip tutorial** always visible; Escape exits; it does not reappear on the next launch |
| 4.4 | Replay tour | Settings → Help & data → **Replay tutorial** restarts it |
| 4.5 | Add a credential after installation | Settings → paste key → **Test** turns the dot green; the composer banner disappears and Send enables **without restarting** |
| 4.6 | Bad credential | **Test** reports the provider's error; nothing is silently marked connected |
| 4.7 | Send a message | Reply streams; **Stop** cancels and restores the draft |
| 4.8 | Second launch while running | Focuses the existing window; no second process |
| 4.9 | Uninstall, keep data | Reinstall shows previous conversations and keys |
| 4.10 | Uninstall, tick **Delete the application data** | `%APPDATA%\app.fusion.chat` and `%LOCALAPPDATA%\app.fusion.chat` are gone |
| 4.11 | Credentials after uninstall | Still in Credential Manager (documented behavior); Settings → **Remove all keys** clears them |
| 4.12 | Upgrade in place | Install a newer build over an older one; conversations and keys survive |
| 4.13 | Silent install | `Fusion_<version>_x64-setup.exe /S` completes with no interface |
| 4.14 | Missing WebView2 | Fusion shows a dialog naming WebView2 with the download link — never a silent no-op |
| 4.15 | NVIDIA slots | Settings → Models lists live entries for both slots; the cast chips read `NVIDIA slot 1 · <model>`; a retired model produces the "unavailable to your key" hint on send |

---

## 5. Publish

- [ ] Publish the installer **and** its `.sha256` file together (attach them
      to the GitHub release; `release\` is gitignored).
- [ ] Release notes (`docs/release-notes-<version>.md`) state: Windows 10
      1803+/11 x64, per-user install, no admin required, that the build is
      unsigned (see below), and the upgrade behaviour.
- [ ] `git log --format='%an <%ae>' | sort -u` shows only the neutral
      identity from §1 before anything is pushed or tagged.
- [ ] Tag the release in version control.

---

## 6. Known gaps — decide before or shortly after each release

| Gap | Consequence | Notes |
|---|---|---|
| **No code signing** | SmartScreen shows "Windows protected your PC" on first run for every user, and reputation resets with each release | Documented in `INSTALL.md`. Note that since August 2024 Microsoft removed EV OIDs from trusted roots, so **neither OV nor EV grants instant trust** — both accrue reputation over time. Azure Trusted Signing is the cheapest credible route if eligible; a self-signed certificate is worthless publicly |
| **No auto-updater** | Users must find and download each new release manually | Add `tauri-plugin-updater` + `createUpdaterArtifacts` when a hosting location exists |
| **No `homepage` in bundle config** | Add/Remove Programs has no help/about link | Set `bundle.homepage` once the public URL exists |
| **NSIS only, x64 only** | No MSI for Intune/SCCM; ARM64 runs emulated | Add the `msi` target and an ARM64 build if needed |
| **Database in the roaming profile** | On domain machines with roaming profiles, the WAL database syncs at logon/logoff | Kept deliberately for parity with the original app; moving to `%LOCALAPPDATA%` would need a migration |
