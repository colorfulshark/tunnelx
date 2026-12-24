"""Linux GUI integration under a private X server and session bus, with a real tray client."""
import os
import subprocess as sp
import sys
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


def until(condition, what, process, timeout=12):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        while loop.pending():
            loop.iteration(False)
        if process.poll() is not None:
            raise AssertionError(f'{process.args[0]} exited ({process.returncode}) waiting for {what}')
        if value := condition():
            return value
        time.sleep(.08)
    sp.run(['xdotool', 'search', '--onlyvisible', '--name', '.', 'getwindowname', '%@'],
           stdout=sys.stderr, timeout=3)
    raise AssertionError('Timeout waiting for ' + what)


def wait_for(condition, what, timeout=12):
    return until(condition, what, gui, timeout)


def wm_ready():
    # Query Openbox's EWMH root property, not just its process state.
    return sp.run(['xdotool', 'get_desktop'], capture_output=True).returncode == 0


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
    key = wait_for(lambda: find(label), label)
    menu.Event(key, 'clicked', dbus.String('', variant_level=1), 0)


wm = sp.Popen(['openbox', '--sm-disable'])
gui = None
try:
    until(wm_ready, 'Openbox startup', wm)
    # Xvfb has no hardware DRI device for WebKitGTK.
    gui = sp.Popen([os.environ['TUNNELX_GUI_TEST']], env=dict(
        os.environ, LIBGL_ALWAYS_SOFTWARE='1', WEBKIT_DISABLE_DMABUF_RENDERER='1'))
    destination, path = wait_for(lambda: watcher.item, 'tray registration')
    icon = bus.get_object(destination, path)
    menu_path = icon.Get('org.kde.StatusNotifierItem', 'Menu',
                         dbus_interface='org.freedesktop.DBus.Properties')
    menu = dbus.Interface(bus.get_object(destination, menu_path), 'com.canonical.dbusmenu')
    wait_for(lambda: find('后台服务在线 · 1 /'), 'running count')
    window = wait_for(visible, 'window', timeout=20)
    sp.check_call(['xdotool', 'windowactivate', '--sync', window, 'key', 'alt+F4'])
    wait_for(lambda: not visible(), 'hidden window')
    click('停止  local')
    wait_for(lambda: find('启动  local'), 'stopped')
    click('启动  local')
    wait_for(lambda: find('后台服务在线 · 1 /'), 'restarted')
    click('打开 TunnelX')
    wait_for(visible, 'restored window')
    click('退出界面')
    assert gui.wait(timeout=10) == 0
finally:
    for process in (gui, wm):
        if process is not None and process.poll() is None:
            process.terminate()
            process.wait(timeout=5)
