"""大肥鱼 Linux 托盘：使用 Ayatana AppIndicator 提供原生图标和右键菜单。"""
import os
import sys
import urllib.request
from urllib.parse import urljoin

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("AyatanaAppIndicator3", "0.1")
from gi.repository import AyatanaAppIndicator3, GLib, Gtk  # noqa: E402


ICON = sys.argv[1] if len(sys.argv) > 1 else ""
SITE = os.environ.get("DSH_PET_SITE_URL", "")
CONTROL = os.environ.get("DAFEIYU_HELPER_CONTROL_URL", "")
PARENT_PID = os.getppid()
Gtk.init([])


def post(endpoint):
    """把托盘动作发回大肥鱼宿主；失败时保留托盘，不影响其它菜单项。"""
    print(f"大肥鱼托盘操作：{endpoint}", file=sys.stderr, flush=True)
    try:
        request = urllib.request.Request(urljoin(SITE, endpoint), data=b"", method="POST")
        urllib.request.urlopen(request, timeout=3).read()
    except Exception as error:
        print(f"大肥鱼托盘请求失败：{error}", file=sys.stderr, flush=True)


def control_pet(action):
    """通过 Helper 的本机临时端口显示或隐藏透明桌宠。"""
    print(f"大肥鱼托盘操作：{action}", file=sys.stderr, flush=True)
    try:
        request = urllib.request.Request(urljoin(CONTROL + "/", action), data=b"", method="POST")
        urllib.request.urlopen(request, timeout=3).read()
    except Exception as error:
        print(f"大肥鱼托盘控制失败：{error}", file=sys.stderr, flush=True)


def menu_item(label, callback):
    """创建单层原生菜单项。"""
    item = Gtk.MenuItem(label=label)
    item.connect("activate", callback)
    return item


def parent_alive():
    """父 Helper 消失后主动结束托盘进程，避免遗留孤儿图标。"""
    if os.getppid() != PARENT_PID:
        Gtk.main_quit()
        return False
    return True


indicator = AyatanaAppIndicator3.Indicator.new(
    "dafeiyu",
    ICON,
    AyatanaAppIndicator3.IndicatorCategory.APPLICATION_STATUS,
)
indicator.set_title("大肥鱼")
indicator.set_icon_full(ICON, "大肥鱼")
indicator.set_status(AyatanaAppIndicator3.IndicatorStatus.ACTIVE)

menu = Gtk.Menu()
menu.append(menu_item("打开桌宠设置", lambda _item: post("/desktop/open-settings")))
menu.append(Gtk.SeparatorMenuItem())
menu.append(menu_item("显示桌宠", lambda _item: control_pet("show")))
menu.append(menu_item("隐藏桌宠", lambda _item: control_pet("hide")))
menu.append(menu_item("重载配置", lambda _item: post("/dsh-pet-7340/reload")))
menu.append(Gtk.SeparatorMenuItem())


def quit_app(_item):
    """退出整个大肥鱼宿主，而不只是关闭托盘。"""
    post("/shutdown")
    Gtk.main_quit()


menu.append(menu_item("退出大肥鱼", quit_app))
menu.show_all()
indicator.set_menu(menu)
GLib.timeout_add_seconds(1, parent_alive)

try:
    Gtk.main()
except KeyboardInterrupt:
    pass
