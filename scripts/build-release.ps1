<#
.SYNOPSIS
    Build the shippable Fusion installer, sanitized and verified.

.DESCRIPTION
    Use this instead of `npm run tauri build` for anything you publish.

    A plain release build embeds the building machine's absolute paths in the
    executable: Rust records panic locations as source paths, including
    dependency paths under the developer's %USERPROFILE%\.cargo\registry. That
    survives `strip = true` and `lto = true`, so the developer's Windows
    username would ship to every user. Cargo's `trim-paths` profile option
    would fix it but is not stable in the pinned toolchain, so this script
    passes `--remap-path-prefix` explicitly.

    Because RUSTFLAGS overrides (not merges with) the rustflags in
    .cargo\config.toml, the static-CRT flag is repeated here.

    Steps: clean frontend build -> release bundle with remapped paths ->
    sanitization verification -> SHA-256 checksum.

.PARAMETER SkipVerify
    Build without running scripts\verify-clean.ps1 afterwards (not for release).

.PARAMETER Names
    Personal names or handles the sanitization check must also reject
    (forwarded to verify-clean.ps1 -Names): the licensor's surname and any
    public handle. Given per run, never stored in the repository.
#>
[CmdletBinding()]
param(
    [switch] $SkipVerify,
    [string[]] $Names = @()
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root

try {
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
    $rustup = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { Join-Path $env:USERPROFILE '.rustup' }

    # Work from a shell that has not picked up the rustup PATH entry.
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
        $cargoBin = Join-Path $cargoHome 'bin'
        if (Test-Path (Join-Path $cargoBin 'cargo.exe')) {
            $env:Path = "$cargoBin;$env:Path"
        } else {
            throw "cargo was not found. Install Rust from https://rustup.rs and try again."
        }
    }

    # Every prefix that could otherwise appear in the binary, mapped to a
    # stable placeholder. Order matters: longest/most specific first.
    $remaps = @(
        "--remap-path-prefix=$cargoHome=/cargo",
        "--remap-path-prefix=$rustup=/rustup",
        "--remap-path-prefix=$root=/fusion",
        "--remap-path-prefix=$(Split-Path -Parent $root)=/src"
    )
    $flags = @('-C', 'target-feature=+crt-static') + $remaps

    # CARGO_ENCODED_RUSTFLAGS, not RUSTFLAGS: the plain variable is split on
    # whitespace, so any path containing a space (common in both user-profile
    # and project folders) would be torn into fragments and silently produce a
    # binary that still leaks paths. The encoded form is unit-separator
    # delimited and space-safe.
    $env:CARGO_ENCODED_RUSTFLAGS = ($flags -join ([string][char]0x1f))
    Remove-Item Env:\RUSTFLAGS -ErrorAction SilentlyContinue

    Write-Host "`n== Fusion release build ==" -ForegroundColor Cyan
    Write-Host "flags: $($flags -join ' ')`n" -ForegroundColor DarkGray

    Write-Host "-> frontend (tsc + vite)" -ForegroundColor Cyan
    npm run build
    if ($LASTEXITCODE -ne 0) { throw "frontend build failed" }

    Write-Host "`n-> tauri bundle (release, NSIS)" -ForegroundColor Cyan
    npm run tauri build
    if ($LASTEXITCODE -ne 0) { throw "tauri build failed" }

    $bundle = Join-Path $root 'target\release\bundle\nsis'
    $installer = Get-ChildItem -Path $bundle -Filter '*-setup.exe' -ErrorAction SilentlyContinue |
        Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if (-not $installer) { throw "no installer produced under $bundle" }

    if (-not $SkipVerify) {
        Write-Host "`n-> sanitization check" -ForegroundColor Cyan
        # A child process so the check's own `exit` cannot end this script;
        # names travel as one ';'-joined argument (powershell -File passes
        # strings, not arrays) and verify-clean splits them again.
        & powershell -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'verify-clean.ps1') -Names ($Names -join ';')
        if ($LASTEXITCODE -ne 0) { throw "sanitization check FAILED - do not publish this build" }
    }

    Write-Host "`n-> checksum" -ForegroundColor Cyan
    $hash = (Get-FileHash -Path $installer.FullName -Algorithm SHA256).Hash.ToLower()
    $checksumFile = "$($installer.FullName).sha256"
    # Plain ASCII with a single LF: the `sha256sum -c` format, which chokes on
    # the CRLF that Set-Content would write.
    [System.IO.File]::WriteAllText($checksumFile, "$hash *$($installer.Name)`n", [System.Text.Encoding]::ASCII)

    Write-Host "`n== Ready to publish ==" -ForegroundColor Green
    Write-Host "installer : $($installer.FullName)"
    Write-Host "size      : $([Math]::Round($installer.Length / 1MB, 1)) MB"
    Write-Host "sha256    : $hash"
    Write-Host "checksum  : $checksumFile"
    Write-Host "`nPublish the installer AND the .sha256 file. See RELEASE-CHECKLIST.md.`n"
} finally {
    Remove-Item Env:\CARGO_ENCODED_RUSTFLAGS -ErrorAction SilentlyContinue
    Pop-Location
}
