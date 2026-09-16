<#
.SYNOPSIS
    Pre-release sanitization check for Fusion.

.DESCRIPTION
    Fails if anything that must not ship is present: developer identity,
    credentials, machine-specific paths, stray local data, or an undeclared
    runtime prerequisite. Scans the source tree as text and any built
    artifacts as raw bytes (ASCII and UTF-16 — PE files store both).

    Identity is derived from the ENVIRONMENT at runtime ($env:USERNAME,
    $env:USERPROFILE, the repo path) rather than hardcoded, so this script
    contains no personal data of its own, works for any contributor, and
    cannot "pass" by excluding itself from the scan. It scans itself.

    One deliberate exemption: LICENSE at the repo root is skipped for the
    bare account-name pattern only, because the PolyForm Noncommercial
    license requires a "Required Notice:" line naming the licensor. Every
    other pattern still runs against it, and a separate check makes sure
    that file never reaches the installer via bundle.licenseFile.

    Run:  powershell -ExecutionPolicy Bypass -File scripts\verify-clean.ps1
    Exit: 0 = clean, 1 = must be fixed before release.

.PARAMETER Extra
    Additional literal strings to treat as forbidden (substring match, every
    file — use for paths and machine names).

.PARAMETER Names
    Additional personal names or handles to forbid (word-boundary match, every
    file except LICENSE at the repo root — use for the licensor's surname and
    any public handle). The environment can only reveal the Windows account
    name, so pass these on the command line for every release; they are never
    stored in the repository. Accepts an array or a ';'-separated string.
#>
[CmdletBinding()]
param(
    [string[]] $Extra = @(),
    [string[]] $Names = @()
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$failures = New-Object System.Collections.Generic.List[string]
$checks = 0

function Add-Failure([string] $message) {
    $script:failures.Add($message)
    Write-Host "  FAIL  $message" -ForegroundColor Red
}
function Write-Pass([string] $message) {
    Write-Host "  ok    $message" -ForegroundColor DarkGray
}

Write-Host "`nFusion release sanitization check" -ForegroundColor Cyan
Write-Host "root: $root`n"

# --- Identity discovered from this machine, never written down here ---------
# Two tiers, because they need different matching:
#
#   strong  - full paths and the machine name. Unambiguous: a substring match
#             is always a real leak.
#   name    - the bare account name. Matched with word boundaries only: a
#             short account name is a substring of ordinary words, and
#             binaries embed word lists (Brotli ships an English dictionary),
#             so an unanchored match fires on unrelated dictionary words and
#             cries wolf. Word boundaries make it meaningful.
$strongLiterals = @()
foreach ($candidate in @($env:USERPROFILE, $root, $env:COMPUTERNAME)) {
    if ($candidate -and $candidate.Length -ge 4) { $strongLiterals += $candidate }
}
$repoParent = Split-Path -Parent $root
if ($repoParent -and $repoParent.Length -ge 4) { $strongLiterals += $repoParent }
$strongLiterals += $Extra
$strongLiterals = $strongLiterals | Sort-Object -Unique

$namePatterns = @()
if ($env:USERNAME -and $env:USERNAME.Length -ge 3) {
    $namePatterns += "\b$([regex]::Escape($env:USERNAME))\b"
}
# Names given on the command line (surname, public handle) get the same
# word-boundary treatment and the same single LICENSE exemption. Splitting on
# ';' lets a wrapper pass them through a child powershell.exe as one string.
foreach ($name in ($Names | ForEach-Object { $_ -split '[;,]' })) {
    $trimmed = $name.Trim()
    if ($trimmed.Length -ge 3) { $namePatterns += "\b$([regex]::Escape($trimmed))\b" }
}
$namePatterns = $namePatterns | Sort-Object -Unique

# --- Generic shapes that identify ANY developer ----------------------------
$identityPatterns = @(
    '[A-Za-z]:\\Users\\[^\\\s"'')]+',          # any Windows user-profile path
    '/(home|Users)/[a-zA-Z0-9._-]+',           # unix home paths
    '[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}'  # email addresses
)

# --- Credential shapes. A false positive is cheap; a leaked key is not. ----
$secretPatterns = @(
    'sk-ant-api[0-9A-Za-z_\-]{6,}',
    'sk-ant-oat[0-9A-Za-z_\-]{6,}',
    'nvapi-[0-9A-Za-z_\-]{6,}',
    'eyJ[0-9A-Za-z_\-]{16,}\.eyJ',
    'AKIA[0-9A-Z]{16}',
    'gh[pousr]_[0-9A-Za-z]{20,}',
    'BEGIN (RSA |OPENSSH |EC )?PRIVATE KEY'
)

# Text scans. release\ holds staged installers — compressed binaries that
# would only produce garbage matches as text; they are byte-scanned in the
# artifact check instead.
$sourceFiles = Get-ChildItem -Path $root -Recurse -File -Force -ErrorAction SilentlyContinue |
    Where-Object {
        $_.FullName -notmatch '\\node_modules\\' -and
        $_.FullName -notmatch '\\target\\' -and
        $_.FullName -notmatch '\\dist\\' -and
        $_.FullName -notmatch '\\release\\' -and
        $_.FullName -notmatch '\\\.git\\' -and
        $_.FullName -notmatch '\\src-tauri\\gen\\'
    }

Write-Host "[1/7] source tree: developer identity ($($sourceFiles.Count) files)"
$checks++
$identityHits = @()
# Generic identity shapes (profile paths, emails) run against every file,
# LICENSE included: nothing in a license text should ever look like those.
$identityHits += $sourceFiles | Select-String -Pattern $identityPatterns -ErrorAction SilentlyContinue
# The bare account name is exempted for exactly one file: LICENSE at the
# repo root. PolyForm Noncommercial 1.0.0 requires a "Required Notice:" line
# naming the licensor, and the license is worthless without it. Nothing else
# in the tree may carry the name, and check [4/7] keeps this file out of the
# installer. Matching by full path, not by name, so a stray LICENSE deeper in
# the tree gets no exemption.
$licensePath = Join-Path $root 'LICENSE'
$nameScanFiles = $sourceFiles | Where-Object { $_.FullName -ne $licensePath }
if ($namePatterns.Count -gt 0) {
    $identityHits += $nameScanFiles | Select-String -Pattern $namePatterns -ErrorAction SilentlyContinue
}
foreach ($literal in $strongLiterals) {
    $identityHits += $sourceFiles | Select-String -Pattern $literal -SimpleMatch -ErrorAction SilentlyContinue
}
if ($identityHits.Count -gt 0) {
    foreach ($hit in ($identityHits | Sort-Object Path, LineNumber -Unique)) {
        Add-Failure "$($hit.Path):$($hit.LineNumber) -> $($hit.Line.Trim())"
    }
} else {
    Write-Pass 'no usernames, home paths, emails, or machine names in source'
}

Write-Host "[2/7] source tree: credential patterns"
$checks++
$secretHits = $sourceFiles | Select-String -Pattern $secretPatterns -ErrorAction SilentlyContinue
if ($secretHits) {
    foreach ($hit in $secretHits) { Add-Failure "$($hit.Path):$($hit.LineNumber) -> possible credential" }
} else {
    Write-Pass 'no API keys, tokens, or private keys in source'
}

Write-Host "[3/7] stray local data and developer artifacts"
$checks++
$strays = Get-ChildItem -Path $root -Recurse -File -Force -ErrorAction SilentlyContinue |
    Where-Object {
        $_.FullName -notmatch '\\node_modules\\' -and
        $_.FullName -notmatch '\\target\\' -and
        $_.Name -match '(^\.env|\.env$|^auth\.json$|^credentials\.json$|^\.credentials\.json$|\.db$|\.db-wal$|\.db-shm$|\.sqlite$|\.pem$|\.pfx$|\.p12$|\.log$|\.stackdump$|\.pdb$|^Thumbs\.db$)'
    }
if ($strays) {
    foreach ($s in $strays) { Add-Failure "stray artifact: $($s.FullName)" }
} else {
    Write-Pass 'no databases, .env, credentials, certificates, logs, dumps, or PDBs'
}

Write-Host "[4/7] installer configuration (no embedded license text)"
$checks++
# LICENSE is the one file allowed to carry the author's name (check [1/7]).
# NSIS would embed that text, name included, in the installer if
# bundle.licenseFile were set, so the key must not appear at all.
$tauriConf = Join-Path $root 'src-tauri\tauri.conf.json'
if (Test-Path $tauriConf) {
    $confText = Get-Content -Path $tauriConf -Raw
    if ($confText -match '"licenseFile"') {
        Add-Failure 'src-tauri\tauri.conf.json sets "licenseFile": the license text names the author and must not be embedded in the installer. Remove the key.'
    } else {
        Write-Pass 'tauri.conf.json does not embed the license text in the installer'
    }
} else {
    Add-Failure 'src-tauri\tauri.conf.json not found'
}

Write-Host "[5/7] built frontend (dist)"
$checks++
$dist = Join-Path $root 'dist'
if (Test-Path $dist) {
    $bad = @()
    $bad += Get-ChildItem -Path $dist -Recurse -File -Force -Filter '*.map' -ErrorAction SilentlyContinue |
        ForEach-Object { "sourcemap in dist: $($_.Name)" }
    $distFiles = Get-ChildItem -Path $dist -Recurse -File -Force
    $bad += $distFiles | Select-String -Pattern ($identityPatterns + $namePatterns + 'sourceMappingURL') -ErrorAction SilentlyContinue |
        ForEach-Object { "dist leak: $($_.Path)" }
    foreach ($literal in $strongLiterals) {
        $bad += $distFiles | Select-String -Pattern $literal -SimpleMatch -ErrorAction SilentlyContinue |
            ForEach-Object { "dist leak: $($_.Path)" }
    }
    if ($bad.Count -gt 0) { $bad | Sort-Object -Unique | ForEach-Object { Add-Failure $_ } }
    else { Write-Pass 'dist has no sourcemaps and no leaked paths' }
} else {
    Write-Pass 'dist not built yet (skipped)'
}

Write-Host "[6/7] release binaries and installer (raw byte scan)"
$checks++
$artifacts = @()
$releaseExe = Join-Path $root 'target\release\fusion.exe'
if (Test-Path $releaseExe) { $artifacts += Get-Item $releaseExe }
$bundleDir = Join-Path $root 'target\release\bundle'
if (Test-Path $bundleDir) {
    $artifacts += Get-ChildItem -Path $bundleDir -Recurse -File -Force -Include '*.exe', '*.msi' -ErrorAction SilentlyContinue
}
# Installers staged for publishing (gitignored; attached to the GitHub
# release). A copy placed here is what actually ships, so it is scanned too.
$stagedDir = Join-Path $root 'release'
if (Test-Path $stagedDir) {
    $artifacts += Get-ChildItem -Path $stagedDir -File -Force -Filter '*.exe' -ErrorAction SilentlyContinue
}

# NOTE: fusion.exe is the authoritative artifact here. The NSIS installer
# stores it LZMA-compressed, so scanning the installer cannot see inside it —
# a clean installer result means nothing on its own.
if ($artifacts.Count -eq 0) {
    Write-Pass 'no release artifacts built yet (skipped)'
} else {
    # Any developer's user-profile path, and the un-remapped cargo registry.
    $binaryPathPatterns = @('[A-Za-z]:\\Users\\[A-Za-z0-9._-]+', '\.cargo\\registry')
    foreach ($artifact in $artifacts) {
        $bytes = [System.IO.File]::ReadAllBytes($artifact.FullName)
        $views = @{
            ASCII = [System.Text.Encoding]::ASCII.GetString($bytes)
            UTF16 = [System.Text.Encoding]::Unicode.GetString($bytes)
        }
        $dirty = $false
        foreach ($view in $views.GetEnumerator()) {
            foreach ($needle in $strongLiterals) {
                # Case-insensitive: Windows paths are case-preserving but not
                # case-sensitive, so an upper-cased variant of the same
                # profile path must still fail.
                if ($view.Value.IndexOf($needle, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
                    Add-Failure "$($artifact.Name) embeds '$needle' ($($view.Key)). Build with scripts\build-release.ps1, which remaps source paths."
                    $dirty = $true
                }
            }
            foreach ($pattern in ($binaryPathPatterns + $namePatterns)) {
                $match = [regex]::Match($view.Value, $pattern, [System.Text.RegularExpressions.RegexOptions]::IgnoreCase)
                if ($match.Success) {
                    $start = [Math]::Max(0, $match.Index - 40)
                    $context = $view.Value.Substring($start, [Math]::Min(110, $view.Value.Length - $start)) -replace '[^\x20-\x7E]', '.'
                    Add-Failure "$($artifact.Name) ($($view.Key)) matches /$pattern/ -> '$($match.Value)' | context: $context"
                    $dirty = $true
                }
            }
        }
        if (-not $dirty) {
            Write-Pass "$($artifact.Name) ($([Math]::Round($artifact.Length / 1MB, 1)) MB) contains no developer identity"
        }
    }
}

Write-Host "[7/7] runtime prerequisites (static CRT)"
$checks++
if (Test-Path $releaseExe) {
    $ascii = [System.Text.Encoding]::ASCII.GetString([System.IO.File]::ReadAllBytes($releaseExe))
    if ($ascii -match 'VCRUNTIME140') {
        Add-Failure 'fusion.exe imports VCRUNTIME140.dll - it needs the VC++ redistributable on the target PC. Expected a static CRT (.cargo\config.toml).'
    } else {
        Write-Pass 'fusion.exe does not depend on the VC++ redistributable'
    }
} else {
    Write-Pass 'release exe not built yet (skipped)'
}

Write-Host ''
if ($failures.Count -eq 0) {
    Write-Host "PASS - $checks checks, nothing to fix." -ForegroundColor Green
    exit 0
}
Write-Host "FAILED - $($failures.Count) issue(s) across $checks checks." -ForegroundColor Red
exit 1
