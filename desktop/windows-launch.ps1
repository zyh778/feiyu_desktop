# 使用随包 Electron 启动后台；双击或登录启动时不保留控制台窗口。
param(
    [Parameter(ValueFromRemainingArguments = $true)]
    [ValidateSet('--settings', '--autostart', '--check')]
    [string[]]$LaunchArguments
)

$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
$electronPath = Join-Path $projectRoot 'runtime\electron\electron.exe'
if ($env:DSH_PET_ELECTRON_PATH) { $electronPath = $env:DSH_PET_ELECTRON_PATH }
$entryPath = Join-Path $projectRoot 'lib\desktop.js'
if (!(Test-Path -LiteralPath $electronPath -PathType Leaf) -or !(Test-Path -LiteralPath $entryPath -PathType Leaf)) {
    throw 'Runtime or build missing. Run npm ci and npm run setup in the project directory first.'
}

$env:DSH_PET_ELECTRON_PATH = $electronPath
$env:ELECTRON_RUN_AS_NODE = '1'
# 检查模式同步返回结果和退出码，便于命令行及自动验证。
if ($LaunchArguments -contains '--check') {
    & $electronPath $entryPath @LaunchArguments
    exit $LASTEXITCODE
}

# 路径始终加引号，项目目录包含空格或中文时仍能正确启动。
$processArguments = @('"' + $entryPath + '"') + @($LaunchArguments)
Start-Process -FilePath $electronPath -ArgumentList $processArguments -WorkingDirectory $projectRoot -WindowStyle Hidden
