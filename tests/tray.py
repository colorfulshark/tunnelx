"""Linux GUI integration under a private X server and session bus, with a real tray client."""
import os
import subprocess as sp
import time

import dbus
import dbus.service
from dbus.mainloop.glib import DBusGMainLoop
from gi.repository import GLib

DBusGMainLoop(set_as_default=True)
bus = dbus.SessionBus()
interface = 'org.kde.StatusNotifierWatcher'


class Watcher(dbus.service.Object):
    item = None

    @dbus.service.method(interface, in_signature='s', out_signature='', sender_keyword='sender')
    def RegisterStatusNotifierItem(self, name, sender=None):
        self.item = (sender, name) if name.startswith('/') else (name, '/StatusNotifierItem')


watcher = Watcher(dbus.service.BusName(interface, bus), '/StatusNotifierWatcher')
loop = GLib.MainContext.default()


def until(condition, what):
    deadline = time.monotonic() + 12
    while time.monotonic() < deadline:
        while loop.pending():
            loop.iteration(False)
        assert gui.poll() is None, 'GUI exited'
        if value := condition():
            return value
        time.sleep(.08)
    raise AssertionError('Timeout waiting for ' + what)


def visible():
    return sp.run(['xdotool', 'search', '--onlyvisible', '--name', '^TunnelX$'],
                  capture_output=True, text=True).stdout.strip()


def flatten(node):
    key, properties, children = node
    yield str(properties.get('label', '')).replace('_', ''), key
    for child in children:
        yield from flatten(child)


def find(label):
    _, layout = menu.GetLayout(0, -1, [])
    items = dict(flatten(layout))
    return items.get(label) or next((v for k,v in items.items() if k.startswith(label)), None)


def click(label):
    key = until(lambda: find(label), label)
    menu.Event(key, 'clicked', dbus.String('', variant_level=1), 0)


wm = sp.Popen(['openbox', '--sm-disable'])
gui = sp.Popen([os.environ['TUNNELX_GUI_TEST']])
try:
    destination, path = until(lambda: watcher.item, 'tray registration')
    icon = bus.get_object(destination, path)
    menu_path = icon.Get('org.kde.StatusNotifierItem', 'Menu',
                         dbus_interface='org.freedesktop.DBus.Properties')
    menu = dbus.Interface(bus.get_object(destination, menu_path), 'com.canonical.dbusmenu')
    until(lambda: find('后台服务在线 · 1 /'), 'running count')
    window = until(visible, 'window')
    sp.check_call(['xdotool', 'windowactivate', '--sync', window, 'key', 'alt+F4'])
    until(lambda: not visible(), 'hidden window')
    click('停止  local')
    until(lambda: find('启动  local'), 'stopped')
    click('启动  local')
    until(lambda: find('后台服务在线 · 1 /'), 'restarted')
    click('打开 TunnelX')
    until(visible, 'restored window')
    click('退出界面')
    assert gui.wait(timeout=10) == 0
finally:
    for process in (gui, wm):
        if process.poll() is None:
            process.terminate()
            process.wait(timeout=5)
