#!/bin/sh
# 安装到当前用户的应用目录，保留已有的桌宠数据和聊天记忆。
set -eu
DAFEIYU_SOURCE=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
DAFEIYU_INSTALL="${XDG_DATA_HOME:-$HOME/.local/share}/dafeiyu-desktop"
DAFEIYU_APPS="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
DAFEIYU_ICONS="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/256x256/apps"
# 同名入口若不是本软件创建的链接，停止安装，避免覆盖用户其他程序。
if [ -e "$HOME/.local/bin/dafeiyu" ] || [ -L "$HOME/.local/bin/dafeiyu" ]; then
    if [ "$(readlink -f -- "$HOME/.local/bin/dafeiyu")" != "$DAFEIYU_INSTALL/dafeiyu" ]; then
        printf '同名命令已经存在，安装停止：%s\n' "$HOME/.local/bin/dafeiyu" >&2
        exit 1
    fi
fi
mkdir -p "$DAFEIYU_INSTALL" "$DAFEIYU_APPS" "$DAFEIYU_ICONS" "$HOME/.local/bin"
if [ "$DAFEIYU_SOURCE" != "$DAFEIYU_INSTALL" ]; then
    cp -a "$DAFEIYU_SOURCE/." "$DAFEIYU_INSTALL/"
fi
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
