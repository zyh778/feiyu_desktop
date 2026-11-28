# 在当前用户开始菜单创建入口；程序及素材继续保留在当前目录。
param([switch]$DesktopShortcut)

$ErrorActionPreference = 'Stop'
$projectRoot = $PSScriptRoot
if (!(Test-Path -LiteralPath (Join-Path $projectRoot 'runtime\electron\electron.exe')) -or
    !(Test-Path -LiteralPath (Join-Path $projectRoot 'lib\desktop.js'))) {
    throw 'Runtime or build missing. Run npm ci and npm run setup first.'
}
$shortcutScript = Join-Path $projectRoot 'desktop\windows-shortcut.ps1'
$programsPath = [Environment]::GetFolderPath('Programs')
& $shortcutScript -ProjectRoot $projectRoot -ShortcutPath (Join-Path $programsPath 'Dafeiyu Desktop.lnk')
if ($DesktopShortcut) {
    $desktopPath = [Environment]::GetFolderPath('Desktop')
    & $shortcutScript -ProjectRoot $projectRoot -ShortcutPath (Join-Path $desktopPath 'Dafeiyu Desktop.lnk')
}
Write-Host 'Dafeiyu shortcut installed for the current user. Keep this project directory in place.'
