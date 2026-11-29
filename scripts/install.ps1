# tinydiff one-line installer for Windows.
#
#   irm https://raw.githubusercontent.com/harsh020508/tinydiff/main/scripts/install.ps1 | iex
#
# Overrides:
#   -Version v0.1.0        install a specific release
#   -InstallDir C:\path    install somewhere other than %LOCALAPPDATA%\tinydiff\bin
#   -NoSetup               download and install, but skip `tinydiff setup`
#   TINYDIFF_REPO=owner/repo  use a fork (directory paths are ignored)

param(
    [string]$Version = "latest",
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA "tinydiff\bin"),
    [switch]$NoSetup
)

$ErrorActionPreference = "Stop"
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
    throw "no published release for $Repo yet; use 'npm i -g @tinydiff/cli && tinydiff setup' or 'cargo install tinydiff && tinydiff setup'"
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

    $profilePath = [string]$PROFILE
    if ($profilePath) {
        $profileDir = Split-Path -Parent $profilePath
        if ($profileDir -and -not (Test-Path -LiteralPath $profileDir)) {
            New-Item -ItemType Directory -Force -Path $profileDir | Out-Null
        }
        if (-not (Test-Path -LiteralPath $profilePath)) {
            Set-Content -LiteralPath $profilePath -Value "# tinydiff profile"
        }
    }

    if (-not $NoSetup) {
        Write-Info "configuring detected agents"
        & $exe setup
        if ($LASTEXITCODE -ne 0) {
            Write-Info "setup skipped; run 'tinydiff setup' after installing an agent"
        }
    }

    Write-Host "tinydiff: ready - reload: . `$PROFILE"
    Write-Host "tinydiff: test:   cd <repo> && claude  (or opencode)"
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
