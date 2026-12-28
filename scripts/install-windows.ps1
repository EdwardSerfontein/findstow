# Installs a built Findstow into %LOCALAPPDATA%\Programs\Findstow and adds
# Desktop and Start menu shortcuts.
#   powershell -ExecutionPolicy Bypass -File scripts\install-windows.ps1 [-Source <folder>]
param(
    [string]$Source = (Join-Path $PSScriptRoot '..\build\windows\x64\runner\Release')
)
$ErrorActionPreference = 'Stop'

$Source = (Resolve-Path $Source).Path
if (-not (Test-Path (Join-Path $Source 'findstow.exe'))) {
    throw "findstow.exe not found in $Source. Build first: flutter build windows --release"
}

$dest = Join-Path $env:LOCALAPPDATA 'Programs\Findstow'
$exe = Join-Path $dest 'findstow.exe'

$running = Get-Process findstow -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -eq $exe }
if ($running) {
    throw 'Findstow is running from the install folder. Close it and run this again.'
}

New-Item -ItemType Directory -Force $dest | Out-Null
Copy-Item (Join-Path $Source '*') $dest -Recurse -Force
Write-Host "Installed to $dest"

$shell = New-Object -ComObject WScript.Shell
$places = @(
    [Environment]::GetFolderPath('Desktop'),
    (Join-Path ([Environment]::GetFolderPath('Programs')) '')
)
foreach ($dir in $places) {
    $lnk = $shell.CreateShortcut((Join-Path $dir 'Findstow.lnk'))
    $lnk.TargetPath = $exe
    $lnk.WorkingDirectory = $dest
    $lnk.IconLocation = "$exe,0"
    $lnk.Description = 'Findstow: one search across everything you keep'
    $lnk.Save()
    Write-Host "Shortcut: $(Join-Path $dir 'Findstow.lnk')"
}
