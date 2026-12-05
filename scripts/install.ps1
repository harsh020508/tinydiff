# tinydiff one-line installer for Windows.
#
#   irm https://github.com/harsh020508/tinydiff/releases/latest/download/install.ps1 | iex
#   irm https://github.com/harsh020508/tinydiff/releases/download/v0.1.1/install.ps1 | iex
#
# `releases/latest/download` follows the newest release; the `releases/download/vX.Y.Z`
# form pins one, so a copied command cannot drift with `main`.
#
# Overrides:
#   -Version v0.1.1        install a specific release
#   -InstallDir C:\path    install somewhere other than %LOCALAPPDATA%\tinydiff\bin
#   -Setup                 also run `tinydiff setup` to wire agent hooks
#   TINYDIFF_REPO=owner/repo  use a fork (directory paths are ignored)

param(
    [string]$Version = "latest",
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA "tinydiff\bin"),
    [switch]$Setup
)

$ErrorActionPreference = "Stop"

# `-Version v0.1.1`, `-Version 0.1.1` and TINYDIFF_VERSION all mean the same tag.
if (-not $Version) {
    $Version = if ($env:TINYDIFF_VERSION) { $env:TINYDIFF_VERSION } else { "latest" }
}
if ($Version -ne "latest") {
    if ($Version -match '^\d') { $Version = "v$Version" }
    if ($Version -notmatch '^v\d+\.\d+\.\d+') {
        throw "not a release version: $Version (expected latest or vX.Y.Z)"
    }
}
# The agent launcher also uses TINYDIFF_REPO, but there it means a project
# directory. Only an `owner/repo` slug is meaningful to the installer.
$configuredRepo = $env:TINYDIFF_REPO
$Repo = "harsh020508/tinydiff"
if ($configuredRepo -and $configuredRepo -match '^[^/\s:]+/[^/\s]+$') {
    $Repo = $configuredRepo
}

function Write-Info([string]$Message) {
    Write-Host "tinydiff: $Message"
}

function No-Release {
    throw "no published release found for $Repo; install from a checkout with 'cargo install --path .' or see https://github.com/$Repo/releases"
}

function Get-ReleaseFile([string]$Uri, [string]$OutFile) {
    try {
        Invoke-WebRequest -UseBasicParsing -Uri $Uri -OutFile $OutFile -ErrorAction Stop
    }
    catch {
        $status = $null
        if ($_.Exception.Response) {
            $status = [int]$_.Exception.Response.StatusCode
        }
        if ($status -eq 404 -or $status -eq [int][Net.HttpStatusCode]::NotFound -or $_.Exception.Message -match '\b404\b') {
            No-Release
        }
        throw "download failed: $($_.Exception.Message)"
    }
}

try {
    $arch = $env:PROCESSOR_ARCHITECTURE
    $target = switch ($arch) {
        "AMD64" { "x86_64-pc-windows-msvc" }
        "ARM64" { "aarch64-pc-windows-msvc" }
        default { throw "no prebuilt Windows binary for $arch; use 'cargo install tinydiff' or the npm package" }
    }

    $archive = "tinydiff-$target.zip"
    if ($Version -eq "latest") {
        $base = "https://github.com/$Repo/releases/latest/download"
    }
    else {
        $base = "https://github.com/$Repo/releases/download/v$($Version.TrimStart('v'))"
    }

    $tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("tinydiff-" + [guid]::NewGuid())
    New-Item -ItemType Directory -Force -Path $tmp | Out-Null

    Write-Info "downloading $archive"
    $zipPath = Join-Path $tmp $archive
    $sumPath = Join-Path $tmp "$archive.sha256"
    Get-ReleaseFile "$base/$archive" $zipPath
    Get-ReleaseFile "$base/$archive.sha256" $sumPath

    $expected = ((Get-Content -Path $sumPath -TotalCount 1) -split "\s+")[0].ToLowerInvariant()
    $actual = (Get-FileHash -Path $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()
    if (-not $expected -or $expected -ne $actual) {
        throw "checksum mismatch for $archive"
    }

    # The checksum file comes from the same release as the archive, so it only
    # proves the download survived intact. When `gh` is installed, also verify
    # the GitHub build-provenance attestation, which ties the bytes to this
    # repository's release workflow. Without `gh` the checksum is the baseline.
    if (Get-Command gh -ErrorAction SilentlyContinue) {
        Write-Info "verifying the build provenance attestation"
        & gh attestation verify $zipPath --repo $Repo 2>&1 | Out-Null
        if ($LASTEXITCODE -ne 0) {
            throw "the attestation for $archive did not verify; refusing to install (re-run with a newer gh, or install by hand from https://github.com/$Repo/releases)"
        }
    }
    else {
        Write-Info "gh is not installed; skipping attestation verification (checksum verified)"
    }

    Expand-Archive -Path $zipPath -DestinationPath $tmp -Force
    New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
    $exe = Join-Path $InstallDir "tinydiff.exe"
    Copy-Item -Path (Join-Path $tmp "tinydiff.exe") -Destination $exe -Force
    Write-Info "installed tinydiff to $exe"

    $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
    if (($userPath -split ";") -notcontains $InstallDir) {
        $newPath = if ([string]::IsNullOrEmpty($userPath)) { $InstallDir } else { "$InstallDir;$userPath" }
        [Environment]::SetEnvironmentVariable("Path", $newPath, "User")
        Write-Info "added $InstallDir to the user PATH"
    }
    $env:Path = "$InstallDir;$env:Path" -replace ';;', ';'

    if ($Setup) {
        Write-Info "configuring detected agents"
        & $exe setup
        if ($LASTEXITCODE -ne 0) {
            Write-Info "setup skipped; run 'tinydiff setup' after installing an agent"
        }
    }

    Write-Host "tinydiff: ready - open a new terminal so PATH updates"
    Write-Host "tinydiff: test:   cd <repo> && tinydiff claude  (or tinydiff opencode)"
    Write-Host "tinydiff: manual: cd <repo> && tinydiff open"
}
catch {
    Write-Host "tinydiff: $($_.Exception.Message)"
    exit 1
}
finally {
    if ($tmp) {
        Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $tmp
    }
}
