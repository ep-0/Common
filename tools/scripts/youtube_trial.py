"""Plays a real YouTube video in the trial window (cb-ui-screens: examples/prototype.rs), out of sight, and takes pictures.
It needs the internet, Windows' web view and a built prototype (all_tests.py builds it).

  python tools/scripts/youtube_trial.py                     play, type, go on, jump, menu, dialog, hidden page
  python tools/scripts/youtube_trial.py --video <id>        with this video
  python tools/scripts/youtube_trial.py --do "wait 6000; say here; quit" --at 5,8     these steps, pictures after 5 and 8 s
  python tools/scripts/youtube_trial.py --click 1130,250@8     a click there in the player after 8 s (pixels of the picture)
  python tools/scripts/youtube_trial.py --bar times --do "..."  beside an essay with times to click on
  python tools/scripts/youtube_trial.py --minimise 10,13     minimised after 10 s and shown again after 13 s
  python tools/scripts/youtube_trial.py --course mechanics-mit-801sc/l4 --do "..."   from this lesson of a course

Focus mode (F11) does not belong in the steps: it takes the window to the screen, in front of what the person does.

What the video did is printed; the pictures are put in target/trial-youtube/. No sound is heard unless --loud is given."""
import argparse, ctypes, os, struct, subprocess, sys, time, zlib
from ctypes import wintypes as wt

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
STEPS = ("wait 7000; say ready; press alt-space; wait 5000; say plays; press f6; press a; press b; wait 900; say typed; "
         "wait 3500; say goes on; press alt-right; wait 1500; say skipped; press ctrl-p; wait 1200; say palette; press escape; "
         "wait 900; press f6; press ctrl-e; wait 1500; say page hidden; press ctrl-w; wait 1500; say shown again; "
         "press alt-space; wait 1500; say plays again; quit")

user, gdi, dwm = ctypes.windll.user32, ctypes.windll.gdi32, ctypes.windll.dwmapi
user.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
for f, args in ((user.GetWindowRect, (wt.HWND, ctypes.POINTER(wt.RECT))), (user.PrintWindow, (wt.HWND, wt.HDC, wt.UINT)),
                (user.GetDC, (wt.HWND,)), (user.ReleaseDC, (wt.HWND, wt.HDC)), (gdi.CreateCompatibleDC, (wt.HDC,)),
                (gdi.CreateCompatibleBitmap, (wt.HDC, ctypes.c_int, ctypes.c_int)), (gdi.SelectObject, (wt.HDC, wt.HGDIOBJ)),
                (gdi.DeleteDC, (wt.HDC,)), (gdi.DeleteObject, (wt.HGDIOBJ,)),
                (gdi.GetDIBits, (wt.HDC, wt.HBITMAP, wt.UINT, wt.UINT, ctypes.c_void_p, ctypes.c_void_p, wt.UINT)),
                (user.SetWindowPos, (wt.HWND, wt.HWND, *(ctypes.c_int,) * 4, wt.UINT)), (user.ShowWindow, (wt.HWND, ctypes.c_int)),
                (user.PostMessageW, (wt.HWND, wt.UINT, wt.WPARAM, wt.LPARAM)), (user.ScreenToClient, (wt.HWND, ctypes.POINTER(wt.POINT)))):
    f.argtypes = args
    f.restype = ctypes.c_void_p if f in (user.GetDC, gdi.CreateCompatibleDC, gdi.CreateCompatibleBitmap, gdi.SelectObject) else ctypes.c_int


def windows_of(pid):
    found, each = [], ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)

    def look(hwnd, _):
        owner = wt.DWORD()
        user.GetWindowThreadProcessId(hwnd, ctypes.byref(owner))
        name = ctypes.create_unicode_buffer(80)
        user.GetClassNameW(hwnd, name, 80)
        area = wt.RECT()
        user.GetWindowRect(hwnd, ctypes.byref(area))
        if owner.value == pid and "Window" in name.value and area.right - area.left > 300:
            found.append(hwnd)
        return True

    user.EnumWindows(each(look), 0)
    return found


def click(hwnd, x, y):
    """In the web view, which is a window in the window. The person's pointer stays where it is."""
    area, inner, each = wt.RECT(), [], ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
    user.GetWindowRect(hwnd, ctypes.byref(area))

    def look(child, _):
        name = ctypes.create_unicode_buffer(80)
        user.GetClassNameW(child, name, 80)
        if name.value == "Chrome_RenderWidgetHostHWND":
            inner.append(child)
        return True

    user.EnumChildWindows(hwnd, each(look), 0)
    if not inner:
        return print("no player to click in")
    at = wt.POINT(area.left + x, area.top + y)
    user.ScreenToClient(inner[0], ctypes.byref(at))
    where = (at.y << 16) | (at.x & 0xFFFF)
    for message, buttons in ((0x0200, 0), (0x0201, 1), (0x0202, 0)):
        user.PostMessageW(inner[0], message, buttons, where)
        time.sleep(0.05)


def picture(hwnd, path):
    area = wt.RECT()
    user.GetWindowRect(hwnd, ctypes.byref(area))
    w, h = area.right - area.left, area.bottom - area.top
    screen = user.GetDC(None)
    dc, bitmap = gdi.CreateCompatibleDC(screen), gdi.CreateCompatibleBitmap(screen, w, h)
    old = gdi.SelectObject(dc, bitmap)
    user.PrintWindow(hwnd, dc, 2)
    gdi.SelectObject(dc, old)
    head = struct.pack("<IiiHHIIiiII", 40, w, -h, 1, 32, 0, 0, 0, 0, 0, 0)
    pixels = ctypes.create_string_buffer(w * h * 4)
    gdi.GetDIBits(dc, bitmap, 0, h, pixels, ctypes.create_string_buffer(head + b"\0" * 16), 0)
    gdi.DeleteDC(dc), gdi.DeleteObject(bitmap), user.ReleaseDC(None, screen)
    data = bytearray(pixels.raw)
    data[0::4], data[2::4], data[3::4] = data[2::4], data[0::4], b"\xff" * (w * h)
    rows = b"".join(b"\0" + data[y * w * 4:(y + 1) * w * 4] for y in range(h))
    part = lambda kind, body: struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))
    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + part(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)) + part(b"IDAT", zlib.compress(rows, 1)) + part(b"IEND", b""))


def main():
    a = argparse.ArgumentParser()
    a.add_argument("--video", default="aqz-KE-bpKQ")
    a.add_argument("--do", default=STEPS)
    a.add_argument("--at", default="7,12,15,19.5,22.7,25.7,28.5", help="pictures after so many seconds")
    a.add_argument("--click", default="", help="x,y@seconds x,y@seconds")
    a.add_argument("--minimise", default="", help="seconds,seconds")
    a.add_argument("--bar", default="long", help="times: an essay with times in the video beside it")
    a.add_argument("--course", default="", help="a course that comes with the app, and one of its lessons")
    a.add_argument("--name", default="trial")
    a.add_argument("--loud", action="store_true")
    a = a.parse_args()
    exe = os.path.join(ROOT, "target", "debug", "examples", "prototype.exe")
    if not os.path.exists(exe):
        sys.exit(f"Missing: {exe} (build it first: python tools/scripts/all_tests.py)")
    out = os.path.join(ROOT, "target", "trial-youtube")
    os.makedirs(out, exist_ok=True)
    # Out of sight Windows would not have the web view draw.
    quiet = "--disable-features=CalculateNativeWinOcclusion" + ("" if a.loud else " --mute-audio")
    env = {**os.environ, "CB_APART": "1", "CB_BAR": a.bar, "CB_OPEN": "youtube", "CB_YOUTUBE": a.video, "CB_DO": a.do,
           "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS": quiet}
    if a.course:
        env = {k: v for k, v in env.items() if k not in ("CB_BAR", "CB_OPEN")}
        env.update(CB_SCREEN="lessons", CB_COURSE=a.course)
    run = subprocess.Popen([exe], env=env, cwd=ROOT)
    try:
        window, began = None, time.time()
        while not window and time.time() - began < 15 and run.poll() is None:
            window = next(iter(windows_of(run.pid)), None)
            time.sleep(0.02)
        if not window:
            sys.exit("No window.")
        user.SetWindowPos(window, None, -5000, 60, 0, 0, 0x0001 | 0x0004 | 0x0010)
        user.ShowWindow(window, 4)
        began = time.time()
        todo = [(float(t), None) for t in a.at.split(",") if t]
        todo += [(float(c.split("@")[1]), c.split("@")[0]) for c in a.click.split()]
        # 7: minimised, 4: shown, both without the keyboard.
        todo += [(float(t), how) for t, how in zip(a.minimise.split(","), (7, 4)) if t]
        for at, what in sorted(todo, key=lambda t: t[0]):
            time.sleep(max(0, began + at - time.time()))
            if run.poll() is None:
                if isinstance(what, int):
                    user.ShowWindow(window, what)
                elif what:
                    click(window, *map(int, what.split(",")))
                else:
                    picture(window, os.path.join(out, f"{a.name}-{at:g}.png"))
        run.wait(timeout=60)
    finally:
        if run.poll() is None:
            run.kill()
            print("It did not end by itself.")
    print("ended with", run.returncode)


main()
