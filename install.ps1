# One-line SHA-256-verified installer for homeworky on Windows (x64).
# Usage:
#   irm https://raw.githubusercontent.com/pueo-labs/homeworky/main/install.ps1 | iex
# Optional environment variables:
#   $env:HOMEWORKY_VERSION      Release tag to install (default: latest, e.g. v0.2.0)
#   $env:HOMEWORKY_INSTALL_DIR  Destination directory (default: %LOCALAPPDATA%\Programs\homeworky)

$ErrorActionPreference = "Stop"

[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12 -bor [Net.SecurityProtocolType]::Tls13

$Repo = "pueo-labs/homeworky"
$Version = if ($env:HOMEWORKY_VERSION) { $env:HOMEWORKY_VERSION } else { "latest" }
if ($Version -ne "latest" -and $Version -notmatch '^v[0-9A-Za-z._+-]+$') {
    throw "HOMEWORKY_VERSION must be latest or a release tag like v0.2.0"
}
$InstallDir = if ($env:HOMEWORKY_INSTALL_DIR) {
    $env:HOMEWORKY_INSTALL_DIR
} else {
    Join-Path $env:LOCALAPPDATA "Programs\homeworky"
}

$arch = if ($env:PROCESSOR_ARCHITECTURE) { $env:PROCESSOR_ARCHITECTURE.ToUpperInvariant() } else { "" }
if ($arch -ne "AMD64" -and -not [Environment]::Is64BitOperatingSystem) {
    throw "No prebuilt Windows release archive for architecture '$arch'. Build from source with: cargo install --git https://github.com/$Repo homeworky"
}

$BaseName = "homeworky-windows-x64"
$ArchiveName = "$BaseName.zip"
$ChecksumName = "$BaseName.sha256"
$BaseUrl = if ($Version -eq "latest") {
    "https://github.com/$Repo/releases/latest/download"
} else {
    "https://github.com/$Repo/releases/download/$Version"
}

$Headers = @{}
if ($env:GH_TOKEN) {
    $Headers["Authorization"] = "Bearer $($env:GH_TOKEN)"
} elseif ($env:GITHUB_TOKEN) {
    $Headers["Authorization"] = "Bearer $($env:GITHUB_TOKEN)"
}

$TmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("homeworky-install-" + [Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $TmpDir | Out-Null

try {
    $ArchivePath = Join-Path $TmpDir $ArchiveName
    $ChecksumPath = Join-Path $TmpDir $ChecksumName

    Write-Host "homeworky-install: Downloading $ArchiveName ($Version)..."
    Invoke-WebRequest -Uri "$BaseUrl/$ArchiveName" -OutFile $ArchivePath -Headers $Headers -UseBasicParsing
    Invoke-WebRequest -Uri "$BaseUrl/$ChecksumName" -OutFile $ChecksumPath -Headers $Headers -UseBasicParsing

    $ExpectedLine = (Get-Content -Raw -Path $ChecksumPath).Trim()
    $ExpectedHash = ($ExpectedLine -split '\s+')[0].ToLowerInvariant()
    if (-not $ExpectedHash -or $ExpectedHash.Length -ne 64) {
        throw "Checksum file '$ChecksumName' is malformed."
    }

    $ActualHash = (Get-FileHash -Algorithm SHA256 -Path $ArchivePath).Hash.ToLowerInvariant()
    if ($ActualHash -ne $ExpectedHash) {
        throw "SHA-256 verification failed (expected $ExpectedHash, got $ActualHash)."
    }
    Write-Host "homeworky-install: SHA-256 verified ($ActualHash)"

    $GhCmd = Get-Command gh -ErrorAction SilentlyContinue
    if ($GhCmd) {
        $HasGhAuth = [bool]($env:GH_TOKEN -or $env:GITHUB_TOKEN)
        if (-not $HasGhAuth) {
            & $GhCmd.Source auth status *> $null
            if ($LASTEXITCODE -eq 0) { $HasGhAuth = $true }
        }
        if ($HasGhAuth) {
            $prevToken = $env:GH_TOKEN
            if (-not $env:GH_TOKEN -and $env:GITHUB_TOKEN) { $env:GH_TOKEN = $env:GITHUB_TOKEN }
            try {
                & $GhCmd.Source attestation verify $ArchivePath --repo $Repo --signer-workflow "pueo-labs/homeworky/.github/workflows/release.yml" *> $null
                if ($LASTEXITCODE -ne 0) {
                    throw "GitHub build provenance attestation verification failed (exit $LASTEXITCODE)."
                }
                Write-Host "homeworky-install: GitHub build provenance attestation verified"
            } finally {
                $env:GH_TOKEN = $prevToken
            }
        } else {
            Write-Host "Note: gh CLI is not authenticated (set GH_TOKEN or run gh auth login); verified SHA-256 checksum only (GitHub build provenance attestation was not checked)."
        }
    } else {
        Write-Host "Note: gh CLI not found; verified SHA-256 checksum only (GitHub build provenance attestation was not checked)."
    }

    $ExtractDir = Join-Path $TmpDir "extracted"
    Expand-Archive -Path $ArchivePath -DestinationPath $ExtractDir -Force

    $SourceDir = Join-Path $ExtractDir $BaseName
    if (-not (Test-Path $SourceDir)) {
        throw "Unexpected archive layout (missing $BaseName folder)."
    }

    New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
    foreach ($Bin in @("homeworky.exe", "homeworky-gui.exe", "homeworky-tui.exe", "homeworky-mcp.exe")) {
        $Src = Join-Path $SourceDir $Bin
        if (Test-Path $Src) {
            Copy-Item -Path $Src -Destination (Join-Path $InstallDir $Bin) -Force
        }
    }
    $AssetsSrc = Join-Path $SourceDir "assets"
    if (Test-Path $AssetsSrc) {
        $AssetsDst = Join-Path $InstallDir "assets"
        New-Item -ItemType Directory -Force -Path $AssetsDst | Out-Null
        Copy-Item -Path (Join-Path $AssetsSrc "*") -Destination $AssetsDst -Force
    }

    $UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
    $PathParts = if ($UserPath) { $UserPath -split ';' | Where-Object { $_ -ne "" } } else { @() }
    if ($PathParts -notcontains $InstallDir) {
        $NewUserPath = (@($PathParts) + $InstallDir) -join ';'
        [Environment]::SetEnvironmentVariable("Path", $NewUserPath, "User")
        Write-Host "homeworky-install: Added $InstallDir to your user PATH."
    }
    if (($env:Path -split ';') -notcontains $InstallDir) {
        $env:Path = "$InstallDir;$env:Path"
    }

    Write-Host "homeworky-install: Installed homeworky, homeworky-gui, homeworky-tui, and homeworky-mcp into $InstallDir"
    $CliExe = Join-Path $InstallDir "homeworky.exe"
    if (Test-Path $CliExe) {
        & $CliExe --version
    }
    Write-Host "homeworky-install: Launch the desktop app with: homeworky-gui"
} finally {
    if (Test-Path $TmpDir) {
        Remove-Item -Recurse -Force -Path $TmpDir -ErrorAction SilentlyContinue
    }
}
