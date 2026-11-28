# tinydiff one-line installer for Windows.
#
#   irm https://raw.githubusercontent.com/harsh020508/tinydiff/main/scripts/install.ps1 | iex
#
# Overrides:
#   -Version v0.1.0        install a specific release
#   -InstallDir C:\path    install somewhere other than %LOCALAPPDATA%\tinydiff\bin

param(
    [string]$Version = "latest",
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA "tinydiff\bin")
)

$ErrorActionPreference = "Stop"
$Repo = if ($env:TINYDIFF_REPO) { $env:TINYDIFF_REPO } else { "harsh020508/tinydiff" }

function Write-Info([string]$Message) {
    Write-Host "tinydiff: $Message"
}

if ($env:PROCESSOR_ARCHITECTURE -ne "AMD64") {
    throw "No prebuilt Windows binary for $env:PROCESSOR_ARCHITECTURE yet. Use 'cargo install tinydiff' or the npm package."
}

$target = "x86_64-pc-windows-msvc"
$archive = "tinydiff-$target.zip"
if ($Version -eq "latest") {
    $base = "https://github.com/$Repo/releases/latest/download"
} else {
    $base = "https://github.com/$Repo/releases/download/v$($Version.TrimStart('v'))"
}

$tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("tinydiff-" + [guid]::NewGuid())
New-Item -ItemType Directory -Force -Path $tmp | Out-Null

try {
    Write-Info "downloading $archive"
    $zipPath = Join-Path $tmp $archive
    $sumPath = Join-Path $tmp "$archive.sha256"
    Invoke-WebRequest -UseBasicParsing -Uri "$base/$archive" -OutFile $zipPath
    Invoke-WebRequest -UseBasicParsing -Uri "$base/$archive.sha256" -OutFile $sumPath

    $expected = ((Get-Content -Path $sumPath -TotalCount 1) -split "\s+")[0].ToLowerInvariant()
    $actual = (Get-FileHash -Path $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()
    if (-not $expected -or $expected -ne $actual) {
        throw "Checksum mismatch for $archive"
    }

    Expand-Archive -Path $zipPath -DestinationPath $tmp -Force
    New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
    Copy-Item -Path (Join-Path $tmp "tinydiff.exe") -Destination (Join-Path $InstallDir "tinydiff.exe") -Force

    $exe = Join-Path $InstallDir "tinydiff.exe"
    Write-Info "installed tinydiff to $exe"
    $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
    if (($userPath -split ";") -notcontains $InstallDir) {
        $newPath = if ([string]::IsNullOrEmpty($userPath)) { $InstallDir } else { "$InstallDir;$userPath" }
        [Environment]::SetEnvironmentVariable("Path", $newPath, "User")
        $env:Path = "$InstallDir;$env:Path"
        Write-Info "added $InstallDir to the user PATH (restart your terminal)"
    }
    Write-Info "configuring detected agents"
    & $exe setup
    if ($LASTEXITCODE -ne 0) {
        Write-Info "setup skipped; run 'tinydiff setup' after installing an agent"
    }
    Write-Info "run your agent in a supported terminal; the rail opens automatically"
}
finally {
    Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $tmp
}
