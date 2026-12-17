<#
.SYNOPSIS
    Measures memory of the ClipStack process group (main process + its WebView2 processes).

.DESCRIPTION
    WebView2 spawns several msedgewebview2.exe processes that may be shared with other apps
    in name only; the command line pins each one to the app's user-data-dir, so filtering on
    the identifier keeps the measurement to this app. Reports working set and private bytes
    for the main process, the WebView2 group and their sum.

.EXAMPLE
    ./scripts/measure.ps1 -Label hidden
#>
param(
    [string]$ProcessName = 'clipstack',
    [string]$PathFilter = '',
    [string]$WebViewMatch = 'com.znpstar.clipstack',
    [string]$Label = ''
)

$ErrorActionPreference = 'Stop'

# PowerShell matches process names case-insensitively, so the legacy ClipStack.exe and the
# Rust clipstack.exe both match 'clipstack'. Filter by executable path to keep one build.
$main = @(Get-Process -Name $ProcessName -ErrorAction SilentlyContinue | Where-Object {
    -not $PathFilter -or ($_.Path -and $_.Path -like $PathFilter)
})
$webviewIds = @(
    Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" |
        Where-Object { $_.CommandLine -and $_.CommandLine -like "*$WebViewMatch*" } |
        Select-Object -ExpandProperty ProcessId
)
$webview = @($webviewIds | ForEach-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue })

function Measure-Group {
    param([object[]]$Processes)
    $ws = 0L
    $priv = 0L
    foreach ($p in $Processes) {
        $ws += $p.WorkingSet64
        $priv += $p.PrivateMemorySize64
    }
    [PSCustomObject]@{
        Count       = $Processes.Count
        WorkingSetMB = [math]::Round($ws / 1MB, 1)
        PrivateMB    = [math]::Round($priv / 1MB, 1)
    }
}

if ($main.Count -eq 0) {
    Write-Host "ClipStack process '$ProcessName' is not running."
    exit 1
}

$mainGroup = Measure-Group $main
$webGroup = Measure-Group $webview

$rows = @(
    [PSCustomObject]@{ Group = 'ClipStack.exe'; Processes = $mainGroup.Count; WorkingSetMB = $mainGroup.WorkingSetMB; PrivateMB = $mainGroup.PrivateMB }
    [PSCustomObject]@{ Group = 'WebView2'; Processes = $webGroup.Count; WorkingSetMB = $webGroup.WorkingSetMB; PrivateMB = $webGroup.PrivateMB }
    [PSCustomObject]@{ Group = 'Total'; Processes = ($mainGroup.Count + $webGroup.Count); WorkingSetMB = [math]::Round($mainGroup.WorkingSetMB + $webGroup.WorkingSetMB, 1); PrivateMB = [math]::Round($mainGroup.PrivateMB + $webGroup.PrivateMB, 1) }
)

if ($Label) { Write-Host "=== $Label ===" }
$rows | Format-Table -AutoSize

Write-Host "Main process ids: $($main.Id -join ', ')"
if ($webviewIds.Count -gt 0) { Write-Host "WebView2 process ids: $($webviewIds -join ', ')" }
