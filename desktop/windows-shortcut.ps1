# 菜单入口和登录自启共用快捷方式创建逻辑，无需注册表或管理员权限。
param(
    [Parameter(Mandatory = $true)][string]$ShortcutPath,
    [Parameter(Mandatory = $true)][string]$ProjectRoot,
    [string]$ExecutablePath,
    [switch]$Autostart
)

$ErrorActionPreference = 'Stop'
$shortcutMarker = 'Dafeiyu desktop pet'
if ($Autostart) { $shortcutMarker = 'X-Dafeiyu-Autostart=true' }
$shell = New-Object -ComObject WScript.Shell
$shortcut = $shell.CreateShortcut($ShortcutPath)
# 保留其他程序或用户创建的同名快捷方式。
if ((Test-Path -LiteralPath $ShortcutPath) -and $shortcut.Description -ne $shortcutMarker) {
    throw "A different shortcut already exists: $ShortcutPath"
}
if ($ExecutablePath) {
    $shortcut.TargetPath = $ExecutablePath
    $shortcut.Arguments = if ($Autostart) { '--autostart' } else { '--settings' }
    $shortcut.WorkingDirectory = Split-Path -Parent $ExecutablePath
} else {
    $launcherPath = Join-Path $ProjectRoot 'desktop\windows-launch.ps1'
    $shortcut.TargetPath = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
    $shortcut.Arguments = '-NoProfile -NonInteractive -WindowStyle Hidden -ExecutionPolicy Bypass -File "' + $launcherPath + '"'
    if ($Autostart) { $shortcut.Arguments += ' --autostart' }
    else { $shortcut.Arguments += ' --settings' }
    $shortcut.WorkingDirectory = $ProjectRoot
}
$shortcut.Description = $shortcutMarker
$shortcut.Save()
