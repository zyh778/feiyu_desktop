#!/bin/sh
set -eu

# 仅在独立的 Xvfb 会话中运行，配置和便携版菜单都放入临时目录。
scratch=$(mktemp -d)
export HOME="$scratch" XDG_DATA_HOME="$scratch/data" XDG_CONFIG_HOME="$scratch/config"
export DAFEIYU_DATA_DIR="$scratch/pet" DAFEIYU_AUTOWHISPER=0
export LC_ALL=C.UTF-8
cp "$1" "$scratch/desktop pet"
ln -s "$PWD/assets" "$scratch/assets"
openbox >"$scratch/wm.log" 2>&1 &
wm=$!

# 退出测试时只停止自己启动的进程。
cleanup() {
  kill "$wm" ${pet_pid:-} 2>/dev/null || true
  rm -rf "$scratch"
}
trap cleanup EXIT
# 等待窗口管理器写完初始工作区，避免模拟任务栏的属性被覆盖。
timeout 10 sh -c 'until xprop -root _NET_WORKAREA | grep -q "1280, 800"; do sleep .1; done'
xprop -root -f _NET_WORKAREA 32c -set _NET_WORKAREA '0, 0, 1280, 752'
RUST_LOG=dafeiyu=debug "$scratch/desktop pet" --settings >"$scratch/app.log" 2>&1 &
pet_pid=$!

# GTK 创建临时窗口时查询可能遇到 BadWindow，重试直到目标窗口可见。
wait_window() {
  timeout 20 sh -c 'until xdotool search --onlyvisible --name "$1" 2>/dev/null; do sleep .2; done' sh "$1" || {
    echo "未显示窗口 $1" >&2
    exit 1
  }
}
pet=$(wait_window '^大肥鱼$')
wait_window '桌宠设置'
xdotool key ctrl+alt+space
wait_window '快捷问答'
# 快捷问答页面执行初始化脚本后才会通过 IPC 确认就绪。
timeout 30 sh -c 'until grep -q "快捷问答首帧预热就绪" "$1"; do sleep .2; done' sh "$scratch/app.log"

# 预留 48 像素底栏，扣除 24 像素画布留白和默认的 36 像素底边距。
eval "$(xdotool getwindowgeometry --shell "$pet")"
test "$((Y + HEIGHT - 24))" -eq 716
entry="$XDG_DATA_HOME/applications/dafeiyu.desktop"
desktop-file-validate "$entry"
grep -Fq "Exec=\"$scratch/desktop pet\" --settings" "$entry"
test -s "$(sed -n 's/^Icon=//p' "$entry")"

# 向左快速甩出桌宠，验证落点位于任务栏上沿。慢机器上渲染帧可能比鼠标事件稀疏。
xdotool key Escape sleep 1 mousemove 1025 580 sleep 1
xdotool mousedown 1 sleep .2 \
  mousemove 940 490 sleep .1 mousemove 850 400 sleep .1 mousemove 760 360 sleep .1 \
  mousemove 670 340 sleep .1 mousemove 580 320 sleep .05 mousemove 490 300 sleep .04 \
  mousemove 370 300 sleep .04 mousemove 250 300 sleep .03 mouseup 1
timeout 35 sh -c 'until xdotool getwindowgeometry --shell "$1" | grep -qx "Y=$2"; do sleep .2; done' sh "$pet" "$((752 + 24 - HEIGHT))"
