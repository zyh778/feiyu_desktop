#!/bin/sh
# 安装到当前用户的应用目录，保留已有的桌宠数据和聊天记忆。
set -eu
DAFEIYU_SOURCE=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
DAFEIYU_INSTALL="${XDG_DATA_HOME:-$HOME/.local/share}/dafeiyu-desktop"
DAFEIYU_APPS="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
DAFEIYU_ICONS="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/256x256/apps"
# 安装前确认随包 Electron 和构建产物已就绪，与 Windows 安装脚本保持一致。
if [ ! -x "$DAFEIYU_SOURCE/runtime/electron/electron" ] || [ ! -f "$DAFEIYU_SOURCE/lib/desktop.js" ]; then
    printf '缺少 Electron 运行时或构建产物，请先在源码目录运行 npm ci && npm run setup。\n' >&2
    exit 1
fi
# 同名入口若不是本软件创建的链接，停止安装，避免覆盖用户其他程序。
if [ -e "$HOME/.local/bin/dafeiyu" ] || [ -L "$HOME/.local/bin/dafeiyu" ]; then
    if [ "$(readlink -f -- "$HOME/.local/bin/dafeiyu")" != "$DAFEIYU_INSTALL/dafeiyu" ]; then
        printf '同名命令已经存在，安装停止：%s\n' "$HOME/.local/bin/dafeiyu" >&2
        exit 1
    fi
fi
mkdir -p "$DAFEIYU_INSTALL" "$DAFEIYU_APPS" "$DAFEIYU_ICONS" "$HOME/.local/bin"
if [ "$DAFEIYU_SOURCE" != "$DAFEIYU_INSTALL" ]; then
    # 仅同步运行所需目录和文件，避免把 .git、dist、.cache 等开发产物复制进用户目录。
    for item in assets desktop lib runtime node_modules dafeiyu install.sh LICENSE README.md package.json; do
        if [ -e "$DAFEIYU_SOURCE/$item" ]; then
            rm -rf "${DAFEIYU_INSTALL:?}/$item"
            cp -a "$DAFEIYU_SOURCE/$item" "$DAFEIYU_INSTALL/"
        fi
    done
fi
chmod +x "$DAFEIYU_INSTALL/dafeiyu" "$DAFEIYU_INSTALL/runtime/electron-helper/tray-appindicator.py"
ln -sfn "$DAFEIYU_INSTALL/dafeiyu" "$HOME/.local/bin/dafeiyu"
cp "$DAFEIYU_INSTALL/assets/logo.png" "$DAFEIYU_ICONS/dafeiyu.png"
cat > "$DAFEIYU_APPS/dafeiyu.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=大肥鱼
Comment=独立透明桌宠 · 完整动画与可配置 AI 陪伴
Exec="$DAFEIYU_INSTALL/dafeiyu" --settings
Icon=dafeiyu
StartupWMClass=dafeiyu
Terminal=false
Categories=Game;Amusement;
StartupNotify=false
EOF
chmod +x "$DAFEIYU_APPS/dafeiyu.desktop"
printf '大肥鱼已安装到 %s\n可以从应用菜单启动，或运行 dafeiyu。\n' "$DAFEIYU_INSTALL"
