"""Win32 helpers for the isolated visual checks."""
import ctypes
import subprocess
import time
from ctypes import wintypes
from pathlib import Path

import win32con as c
import win32gui as g
import win32process as wp
import win32ui
from PIL import Image

ctypes.windll.user32.SetProcessDPIAware()
get_prop = ctypes.windll.user32.GetPropW
get_prop.argtypes = [wintypes.HWND, wintypes.LPCWSTR]
root = Path(__file__).resolve().parents[1]
proc: subprocess.Popen
h: int


def wait(test):
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        value = test()
        if value:
            return value
        time.sleep(0.01)
    raise TimeoutError("Timed out waiting for the test window")


def window():
    found = []

    def collect(hwnd, _):
        if wp.GetWindowThreadProcessId(hwnd)[1] == proc.pid and g.IsWindowVisible(hwnd):
            found.append(hwnd)

    g.EnumWindows(collect, None)
    return found[0] if found else None


def stop():
    if proc.poll() is None:
        g.PostMessage(h, c.WM_CLOSE, 0, 0)
        try:
            proc.wait(3)
        except subprocess.TimeoutExpired:
            proc.terminate()
            proc.wait()


def shot(name):
    time.sleep(0.5)
    _, _, width, height = g.GetClientRect(h)
    dc = g.GetDC(h)
    src = win32ui.CreateDCFromHandle(dc)
    dst = src.CreateCompatibleDC()
    bitmap = win32ui.CreateBitmap()
    try:
        bitmap.CreateCompatibleBitmap(src, width, height)
        dst.SelectObject(bitmap)
        if not ctypes.windll.user32.PrintWindow(h, dst.GetSafeHdc(), 3):
            raise RuntimeError("Could not capture test window")
        image = Image.frombuffer(
            "RGB", (width, height), bitmap.GetBitmapBits(True), "raw", "BGRX", 0, 1
        )
        image.thumbnail((1000, 720))
        image.save(root / "bench" / name)
    finally:
        dst.DeleteDC()
        src.DeleteDC()
        g.ReleaseDC(h, dc)
        g.DeleteObject(bitmap.GetHandle())


def click(x, y):
    scale = ctypes.windll.user32.GetDpiForWindow(h) / 96
    point = round(x * scale) + (round(y * scale) << 16)
    for message in (c.WM_LBUTTONDOWN, c.WM_LBUTTONUP):
        g.SendMessage(h, message, 0, point)


def key(code):
    g.PostMessage(h, c.WM_KEYDOWN, code, 0)


def frame(number):
    wait(lambda: get_prop(h, "NativeBenchFrame") == number)


def detail(number):
    wait(lambda: get_prop(h, "NativeBenchDetail") == number)
