"""Isolated Windows UI checks using synthetic data."""
import contextlib
import json
import sqlite3
import ctypes
import shutil
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path
from time import sleep
import probe as b
from probe import c, click, frame, g, root, wait
version = tomllib.loads((root / 'Cargo.toml').read_text(encoding='utf-8'))['package']['version']
exe = root / 'release' / f'EhViewer-Windows11-{version}-x64.exe'

@contextlib.contextmanager
def app(*args):
    (root / 'bench').mkdir(exist_ok=True)
    b.proc = subprocess.Popen([exe, '--demo', '--bench', *args])
    try:
        for _ in range(300):
            b.h = b.window()
            if b.h:
                break
            sleep(0.1)
        if not b.h:
            raise TimeoutError('bench window')
    except BaseException:
        b.proc.terminate()
        b.proc.wait()
        raise
    folder = Path(tempfile.gettempdir()) / f'ehv-native-bench-{b.proc.pid}'
    try:
        assert g.GetClassName(b.h) == 'EhViewerNative.Bench'
        frame(100)
        yield folder
    finally:
        b.stop()
        if b.proc.returncode == 0 and (folder / 'instance.lock').is_file() and (not folder.is_symlink()) and (not folder.is_junction()):
            shutil.rmtree(folder)

def row(i):
    click(446, 88 + i * 45)
    sleep(0.18)

def edit(i, value, masked=False):
    if isinstance(i, tuple):
        click(*i)
        sleep(0.18)
    else:
        row(i)

    def field():
        controls = []
        g.EnumChildWindows(b.h, lambda hwnd, _: controls.append(hwnd) if g.IsWindowVisible(hwnd) and g.GetClassName(hwnd).lower() == 'edit' else None, None)
        return controls[0] if controls else 0
    box = wait(field)
    if masked:
        assert g.GetWindowLong(box, c.GWL_STYLE) & c.ES_PASSWORD
    g.SendMessage(box, c.WM_SETTEXT, 0, value)
    if i == (420, 598):
        click(310, 54)
    else:
        g.PostMessage(box, c.WM_KEYDOWN, c.VK_RETURN, 0)
    sleep(0.1)
    wait(lambda: not field())

def back():
    click(825, 665)
    sleep(0.16)

def search():
    with app() as tmp:
        def edit_box():
            fields = []
            g.EnumChildWindows(b.h, lambda hwnd, _: fields.append(hwnd) if g.IsWindowVisible(hwnd) and g.GetClassName(hwnd).lower() == 'edit' else None, None)
            return fields[0] if fields else 0
        history = tmp / 'history.bin'
        click(140, 72)
        box = wait(edit_box)
        g.SendMessage(box, c.WM_SETTEXT, 0, 'Ex')
        sleep(0.18)
        g.SendMessage(box, c.WM_SETTEXT, 0, 'Example')
        sleep(0.27)
        assert b.get_prop(b.h, 'NativeBenchFrame') == 100
        frame(101)
        assert edit_box() == box
        frame(100)
        assert not history.exists()
        click(947, 77)
        sleep(0.5)
        assert not history.exists()
        click(140, 72)
        box = wait(edit_box)
        g.PostMessage(box, c.WM_KEYDOWN, c.VK_RETURN, 0)
        wait(history.exists)
        saved = history.read_bytes()
        assert b'Example' not in saved
        click(28, 166)
        click(173, 242)
        click(180, 289)
        box = wait(edit_box)
        g.SendMessage(box, c.WM_SETTEXT, 0, 'Sample Author, 示例 Artist')
        click(765, 289)
        sleep(0.6)
        b.shot('desktop-authors.png')
        click(135, 287)
        sleep(0.5)
        click(140, 72)
        box = wait(edit_box)
        buf = ctypes.create_unicode_buffer(256)
        g.SendMessage(box, c.WM_GETTEXT, len(buf), ctypes.addressof(buf))
        assert buf.value == 'Sample Author'
        assert history.read_bytes() == saved
        g.PostMessage(box, c.WM_KEYDOWN, c.VK_ESCAPE, 0)
        sleep(0.2)
        click(28, 166)
        def authors():
            return json.loads((tmp/'settings.json').read_text(encoding='utf-8'))['favorite_authors']
        assert len(authors()) == 2
        click(204, 287)
        wait(lambda: len(authors()) == 1)
        assert authors() == ['示例 Artist']
        print('enter-only history and favorite author search ok')

def navigation():
    with app() as profile:
        def capture(name):
            b.shot(name)
            with b.Image.open(root / 'bench' / name) as image:
                return image.crop((80, 175, 940, 640)).tobytes()
        before = capture('list-start.png')
        g.SendMessage(b.h, c.WM_MOUSEWHEEL, (-240 & 65535) << 16, 0)
        sleep(0.5)
        home = capture('list-scrolled.png')
        assert home != before
        click(28, 78)
        frame(100)
        hot = capture('hot-start.png')
        click(28, 29)
        assert capture('list-return.png') == home
        click(28, 78)
        assert capture('hot-return.png') == hot
        def labels(name):
            b.shot(name)
            with b.Image.open(root / 'bench' / name) as image:
                return image.crop((76, 80, 440, 153)).tobytes()
        click(28, 122)
        default = labels('queue-default.png')
        click(270, 136)
        selected = labels('queue-filter.png')
        assert default != selected
        click(28, 29)
        click(28, 122)
        assert labels('queue-return.png') == selected
        folder = profile / 'Downloads' / '已完成' / 'Volume 2'
        folder.mkdir(parents=True)
        for page in (2, 10):
            b.Image.new('RGB', (240, 320), 'navy').save(folder / f'{page}.png')
        click(350, 135)
        sleep(0.6)
        b.shot('queue-local.png')
        click(165, 190)
        frame(1)
        b.key(c.VK_ESCAPE)
        frame(100)
        assert b.get_prop(b.h, 'NativeBenchQueue') == 1
        print('local gallery list, reading and return ok')
        print('list navigation, queue filter and scroll restore ok')

    for x in (347, 460):
        with app():
            click(99, 119)
            g.SendMessage(b.h, c.WM_MOUSEWHEEL, (-120 & 65535) << 16, 0)
            sleep(0.8)
            click(x + 30, 165)
            sleep(0.25)
            fields = []
            g.EnumChildWindows(b.h, lambda hwnd, _: fields.append(hwnd) if g.IsWindowVisible(hwnd) and g.GetClassName(hwnd).lower() == 'edit' else None, None)
            assert len(fields) == 1
            scale = ctypes.windll.user32.GetDpiForWindow(b.h) / 96
            pos = g.ScreenToClient(b.h, g.GetWindowRect(fields[0])[:2])
            left, top = [round(n / scale) for n in pos]
            # One wheel notch scrolls 72 logical pixels. Edit inset is (7, 6).
            assert abs(left - (x + 7)) <= 1 and abs(top - (222 - 72 + 6)) <= 1
    print('advanced field alignment ok')

def panel():
    with app() as tmp:
        b.shot('desktop-home.png')
        # Populate only the isolated test profile, including a renamed gallery outside the queue.
        with contextlib.closing(sqlite3.connect(tmp / 'queue.db')) as db:
            db.execute("INSERT INTO downloaded_history VALUES(10002, 'Example', 'sample/renamed', 60, NULL, 0)")
            db.commit()
        click(28, 78)
        b.shot('desktop-hot.png')
        click(28, 29)
        sleep(0.5)
        click(99, 119)
        b.shot('desktop-advanced.png')
        g.SendMessage(b.h, c.WM_MOUSEWHEEL, (-120 & 65535) << 16, 0)
        sleep(0.6)
        b.shot('desktop-advanced-scroll.png')
        g.SendMessage(b.h, c.WM_MOUSEWHEEL, 120 << 16, 0)
        sleep(0.6)
        click(195, 237)
        b.shot('desktop-rating.png')
        b.key(27)
        sleep(0.15)
        b.key(27)
        sleep(0.4)
        b.shot('desktop-closed.png')
        click(267, 173)
        scale = ctypes.windll.user32.GetDpiForWindow(b.h) / 96
        g.SendMessage(b.h, c.WM_MOUSEMOVE, 0, round(740 * scale) | (round(172 * scale) << 16))
        b.shot('desktop-added.png')
        for _ in range(480):
            if len(list(tmp.rglob('*.jpg'))) == 100:
                break
            sleep(0.15)
        assert len(list(tmp.rglob('*.jpg'))) == 100, len(list(tmp.rglob('*.jpg')))
        sleep(0.45)
        originals = sorted(tmp.rglob('*.jpg'))
        parent = originals[0].parent.parent
        click(28, 122)
        b.shot('desktop-queue.png')
        click(816, 694)
        b.shot('desktop-unselected.png')
        click(162, 192)
        b.shot('desktop-selected.png')
        click(816, 694)
        click(860, 195)
        b.shot('desktop-label.png')

        def label_open():
            fields = []
            g.EnumChildWindows(b.h, lambda hwnd, _: fields.append(hwnd) if g.IsWindowVisible(hwnd) and g.GetClassName(hwnd).lower() == 'edit' else None, None)
            return bool(fields)
        assert label_open()
        click(645, 387)
        assert label_open(), 'empty label must not clear current assignment'
        click(648, 430)
        wait(lambda: not label_open())
        click(860, 195)
        wait(label_open)
        click(343, 309)
        wait(lambda: not label_open())
        print('label_close_and_select', True)
        sleep(0.45)
        click(935, 193)
        b.shot('desktop-delete.png')
        click(330, 359)
        sleep(0.3)
        wait(lambda: (tmp/'settings.json').exists())
        assert json.loads((tmp/'settings.json').read_text(encoding='utf-8'))['erase_download_files']
        click(492, 402)
        click(935, 193)
        b.shot('desktop-remember-delete.png')
        click(330, 359)
        sleep(0.3)
        assert not json.loads((tmp/'settings.json').read_text(encoding='utf-8'))['erase_download_files']
        click(492, 402)
        sleep(0.2)
        click(28, 166)
        b.shot('desktop-settings.png')
        click(411, 486)
        b.shot('desktop-number.png')
        click(100, 65)
        sleep(0.2)
        click(219, 351)
        b.shot('desktop-sources.png')
        click(170, 143)
        sleep(0.25)
        click(280, 158)
        sleep(0.15)
        edit((420, 598), '1,21,71')
        back()
        click(280, 158)
        sleep(0.3)
        click(420, 598)
        sleep(0.2)
        fields = []
        g.EnumChildWindows(b.h, lambda hwnd, _: fields.append(hwnd) if g.IsWindowVisible(hwnd) and g.GetClassName(hwnd).lower() == 'edit' else None, None)
        assert len(fields) == 1 and g.SendMessage(fields[0], c.WM_GETTEXTLENGTH, 0, 0) == 1
        g.PostMessage(fields[0], c.WM_KEYDOWN, c.VK_ESCAPE, 0)
        sleep(0.2)
        print('cancel_bulk_restores_cuts', True)
        edit((420, 598), '1,51')
        b.shot('desktop-grid.png')
        b.key(c.VK_RIGHT)
        sleep(0.22)
        b.key(c.VK_LEFT)
        sleep(0.2)
        click(913, 665)
        sleep(0.3)
        edit((764, 279), 'Vol-A')
        edit((764, 325), 'Vol-B')
        b.shot('desktop-cuts.png')
        click(270, 680)
        click(905, 670)
        b.shot('desktop-delete-source.png')
        from PIL import Image, ImageChops
        with Image.open(root / 'bench' / 'desktop-delete-source.png') as im:
            assert any((r > 185 and r - g > 60 for r, g, bv in im.convert('RGB').crop((235, 176, 818, 212)).getdata())), 'missing permanent removal warning'
        b.key(c.VK_ESCAPE)
        sleep(0.3)
        assert all((f.is_file() for f in originals))
        click(270, 680)
        click(905, 670)
        b.shot('desktop-confirm.png')
        wait(lambda: (parent / 'Vol-B').is_dir())
        assert len(list((parent / 'Vol-A').glob('*.jpg'))) == 50
        assert (parent / 'Vol-B' / '00000001.jpg').read_bytes() == originals[50].read_bytes()
        assert all((f.is_file() for f in originals))
        print('split_renumber_keep', True)

        def ready(x, y):
            b.shot('desktop-rename.png')
            with Image.open(root / 'bench' / 'desktop-rename.png') as im:
                r, g, bv = im.getpixel((x, y))[:3]
                return r - bv > 22 if y == 620 else bv - r > 90
        wait(lambda: ready(102, 351))
        click(290, 351)
        sleep(0.8)
        edit((295, 85), 'Vol-')
        click(180, 241)
        click(180, 142)
        click(866, 255)
        sleep(0.35)
        edit((290, 669), 'Collected')
        b.shot('desktop-merge.png')
        click(560, 678)
        sleep(0.45)
        click(908, 665)
        sleep(0.25)
        b.shot('desktop-merge-confirm.png')
        b.key(c.VK_ESCAPE)
        sleep(0.25)
        assert not (parent / 'Collected').exists() and all(f.is_file() for f in originals)
        click(560, 678)
        sleep(0.45)
        click(908, 665)
        sleep(0.3)
        wait(lambda: (parent / 'Collected').is_dir())
        assert all(((parent / 'Collected' / f.name).read_bytes() == f.read_bytes() for f in originals))
        print('merge_byte_match', True)
        wait(lambda: ready(102, 351))
        click(752, 351)
        wait(lambda: ready(811, 351))
        click(141, 351)
        wait(lambda: ready(785, 620))
        b.key(c.VK_DOWN)
        sleep(0.18)
        b.key(c.VK_SPACE)
        b.shot('desktop-skip.png')
        b.key(c.VK_RETURN)
        sleep(0.18)
        click(712, 91)
        b.shot('desktop-filter.png')

        def button(name):
            with Image.open(root / 'bench' / name) as im:
                return im.crop((780, 612, 900, 630))
        assert ImageChops.difference(button('desktop-skip.png'), button('desktop-rename.png')).getbbox()
        assert not ImageChops.difference(button('desktop-filter.png'), button('desktop-rename.png')).getbbox()
        b.key(27)
        sleep(0.2)
        b.key(27)
        sleep(0.2)
        for _ in range(2):
            g.SendMessage(b.h, c.WM_MOUSEWHEEL, (-360 & 65535) << 16, 0)
            sleep(0.5)
        b.shot('desktop-index-settings.png')
        b.key(c.VK_END)
        sleep(0.3)
        b.shot('desktop-backup.png')
        click(183, 663)
        wait(lambda: list((tmp / 'Backups').glob('*.json')))
        sleep(0.3)
        click(194, 579)
        b.shot('desktop-backup-full.png')
        click(183, 663)
        wait(lambda: list((tmp / 'Backups').glob('*.ehb')))
        print('backup modes ok')

def reader():
    with app():
        click(155, 242)
        b.detail(2)
        b.shot('desktop-detail.png')
        click(370, 117)
        click(476, 296)
        b.detail(1000)
        b.shot('desktop-preview.png')
        g.SendMessage(b.h, c.WM_MOUSEWHEEL, (-120 & 65535) << 16, 0)
        b.shot('desktop-preview-scroll.png')
        click(306, 690)
        b.detail(1020)
        click(166, 135)
        frame(21)
        click(402, 24)
        b.shot('desktop-direction.png')
        click(402, 92)
        b.key(c.VK_RIGHT)
        frame(20)
        click(400, 25)
        click(403, 125)
        sleep(0.4)
        b.key(c.VK_HOME)
        frame(1)
        click(503, 23)
        click(507, 192)
        sleep(0.3)
        click(601, 24)
        b.shot('desktop-vertical.png')
        b.key(70)
        sleep(0.35)
        b.shot('desktop-full.png')
        sleep(2.2)
        b.shot('desktop-idle.png')
        b.key(27)
        sleep(0.5)
        click(402, 25)
        click(403, 56)
        sleep(0.35)
        click(350, 23)
        frame(100)
        b.key(27)
        b.detail(2)
        click(374, 293)
        frame(100)
        b.key(27)
        b.detail(2)
        b.key(27)
        b.detail(0)
        print('reader ok')
if __name__ == '__main__':
    if 'panel' not in sys.argv:
        reader()
    if 'reader' not in sys.argv:
        search()
        navigation()
        panel()
