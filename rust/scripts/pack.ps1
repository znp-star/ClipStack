<#
.SYNOPSIS
    Builds the ClipStack NSIS installer, portable zip and Tauri updater manifest.

.DESCRIPTION
    Runs the Vite build, the Tauri NSIS bundle (signed for the updater when
    TAURI_SIGNING_PRIVATE_KEY / TAURI_SIGNING_PRIVATE_KEY_PATH is available) and writes
    `latest.json` for the static updater endpoint. Release notes come from the matching
    CHANGELOG.md section unless -ReleaseNotes is given.

.PARAMETER Version
    SemVer version, e.g. 1.0.0. Must have a non-empty `## <version>` section in CHANGELOG.md.

.PARAMETER Tag
    Git tag used in the download URL of `latest.json`. Defaults to `v<Version>`.

.EXAMPLE
    ./scripts/pack.ps1 -Version 1.0.0
#>
param(
    [Parameter(Mandatory = $true)]
    [string]$Version,

    [string]$ReleaseNotes,
    [string]$Tag
)

$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$repoRoot = Split-Path -Parent $root
$bundleDir = Join-Path $root 'target\release\bundle\nsis'
$output = Join-Path $root 'artifacts\releases'
$notesFile = Join-Path $root "artifacts\release-notes-$Version.md"

if ($Version -notmatch '^\d+\.\d+\.\d+$') {
    throw "版本号必须是 x.y.z，实际是 '$Version'"
}
if (-not $Tag) { $Tag = "v$Version" }

New-Item -ItemType Directory -Force -Path (Split-Path -Parent $notesFile) | Out-Null

if (-not $ReleaseNotes) {
    $changelog = Join-Path $repoRoot 'CHANGELOG.md'
    if (-not (Test-Path $changelog)) {
        throw "CHANGELOG.md not found: $changelog"
    }

    $escaped = [regex]::Escape($Version)
    $section = [regex]::Match(
        (Get-Content $changelog -Raw),
        "(?ms)^##[ \t]*\[?v?$escaped\]?[^\r\n]*\r?\n(.*?)(?=^##[ \t]|\z)"
    )
    if (-not $section.Success) {
        throw "CHANGELOG.md has no section for $Version. Add one before packing."
    }

    $body = $section.Groups[1].Value.Trim()
    if ([string]::IsNullOrWhiteSpace($body)) {
        throw "CHANGELOG.md section for $Version is empty. Write what changed in this release."
    }

    [System.IO.File]::WriteAllText($notesFile, $body, (New-Object System.Text.UTF8Encoding($false)))
} else {
    $body = $ReleaseNotes.Trim()
    if ([string]::IsNullOrWhiteSpace($body)) {
        throw 'ReleaseNotes must not be empty.'
    }
    [System.IO.File]::WriteAllText($notesFile, $body, (New-Object System.Text.UTF8Encoding($false)))
}

if (-not $env:TAURI_SIGNING_PRIVATE_KEY -and -not $env:TAURI_SIGNING_PRIVATE_KEY_PATH) {
    $defaultKey = Join-Path $env:USERPROFILE '.tauri\clipstack-updater.key'
    if (Test-Path $defaultKey) {
        $env:TAURI_SIGNING_PRIVATE_KEY = (Get-Content $defaultKey -Raw).Trim()
    } else {
        throw '缺少更新签名私钥：设置 TAURI_SIGNING_PRIVATE_KEY / TAURI_SIGNING_PRIVATE_KEY_PATH，或使用 vpk/tauri signer generate 生成。'
    }
}

# GitHub Actions turns an unset secret into an empty string; the Tauri signer expects the
# password variable to be absent when the key has no password.
if ($env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD -eq '') {
    Remove-Item Env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD -ErrorAction SilentlyContinue
}

if (Test-Path $bundleDir) { Remove-Item $bundleDir -Recurse -Force }

$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
Push-Location $root
try {
    pnpm tauri build --bundles nsis
    if ($LASTEXITCODE -ne 0) { throw 'tauri build failed' }
} finally {
    Pop-Location
}

$setup = Get-ChildItem $bundleDir -Filter "ClipStack_${Version}_x64-setup.exe" -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $setup) {
    throw "未找到安装包 ClipStack_${Version}_x64-setup.exe（目录 $bundleDir）"
}
$signatureFile = "$($setup.FullName).sig"
if (-not (Test-Path $signatureFile)) {
    throw "缺少更新签名文件 $signatureFile；请确认已设置 TAURI_SIGNING_PRIVATE_KEY 且 tauri.conf.json 开启 createUpdaterArtifacts。"
}

New-Item -ItemType Directory -Force -Path $output | Out-Null
Copy-Item $setup.FullName (Join-Path $output $setup.Name) -Force
Copy-Item $notesFile (Join-Path $output "release-notes-$Version.md") -Force

# Portable zip: the standalone executable; WebView2 comes from Windows 11 itself.
$portableDir = Join-Path $root 'artifacts\portable'
if (Test-Path $portableDir) { Remove-Item $portableDir -Recurse -Force }
New-Item -ItemType Directory -Force -Path $portableDir | Out-Null
Copy-Item (Join-Path $root 'target\release\clipstack.exe') (Join-Path $portableDir 'ClipStack.exe') -Force
$portableZip = Join-Path $output 'ClipStack-win-Portable.zip'
if (Test-Path $portableZip) { Remove-Item $portableZip -Force }
Compress-Archive -Path (Join-Path $portableDir 'ClipStack.exe') -DestinationPath $portableZip

$downloadUrl = "https://github.com/znp-star/ClipStack/releases/download/$Tag/$($setup.Name)"
$latest = [ordered]@{
    version   = $Version
    notes     = (Get-Content $notesFile -Raw)
    pub_date  = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
    platforms = [ordered]@{
        'windows-x86_64' = [ordered]@{
            signature = (Get-Content $signatureFile -Raw).Trim()
            url       = $downloadUrl
        }
    }
}
$latestPath = Join-Path $output 'latest.json'
[System.IO.File]::WriteAllText(
    $latestPath,
    ($latest | ConvertTo-Json -Depth 8),
    (New-Object System.Text.UTF8Encoding($false))
)

Write-Host "Artifacts in $output"
Get-ChildItem $output | Select-Object Name, @{n = 'MB'; e = { [math]::Round($_.Length / 1MB, 2) } } | Format-Table -AutoSize
