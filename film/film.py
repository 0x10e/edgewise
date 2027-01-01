"""Half a minute about Edgewise. Everything in it is the program itself: it paints its own views (`edgewise --render`), and the
windows with files are pictures of real ones with made-up files.

    python film/film.py out.mp4            the whole film
    python film/film.py out.png 8.2 16     single moments, side by side
"""
import math, os, subprocess, sys
from concurrent.futures import ProcessPoolExecutor
from functools import lru_cache
import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
EXE, WORK, PICS = (os.path.join(ROOT, *p) for p in (("target", "release", "edgewise.exe"), ("target", "film"), ("docs", "images")))
W, H, FPS, LONG = 1920, 1080, 60, 30.0
BEAT = 60 / 96
TYPED = ["", "t", "ti", "tim", "time", "timer", "timer 1", "timer 10"]


# ---- what the program paints ----

def wallpaper(w=W * 2, h=H * 2):
    y, x = np.mgrid[0:h, 0:w].astype(np.float32)
    x, y = x / w, y / h
    u, v = x + 0.16 * np.sin(3.1 * y) + 0.05 * np.sin(7 * y + 2 * x), y + 0.18 * np.sin(2.6 * x + 1.3) + 0.05 * np.sin(6 * x)
    c = np.array([[9, 18, 42], [18, 52, 120], [46, 120, 214], [126, 196, 240]], np.float32)
    t = np.clip(0.55 * (1 - v) + 0.5 * np.exp(-((u - 0.74) ** 2 * 5 + (v - 0.28) ** 2 * 7)) + 0.10 * np.sin(9 * (u * 0.7 + v)), 0, 1) * 2.6
    i = np.clip(t.astype(int), 0, 2)
    f = (t - i)[..., None]
    p = c[i] * (1 - f * f * (3 - 2 * f)) + c[i + 1] * f * f * (3 - 2 * f)
    return Image.fromarray(np.clip(p + np.random.default_rng(1).normal(0, 1.2, p.shape), 0, 255).astype(np.uint8))


def paint(name, view, *more):
    """A whole screen with the bar and something open, twice as large as the film."""
    to = os.path.join(WORK, name + ".png")
    if os.path.exists(to):
        return
    wall, part = Image.open(os.path.join(WORK, "wall.png")), os.path.join(WORK, name + ".part.png")
    args = [EXE, "--render", "bar", part, *view, *more]
    # Once for the size, and again with the piece of the wallpaper that lies behind.
    subprocess.run([*args, "scale=0.5"], check=True)
    w, h = (4 * n for n in Image.open(part).size)
    side = "right" in name
    w, h = (min(w, W * 2), min(h, H * 2))
    box = (W * 2 - w if side else 0, H * 2 - h, W * 2 if side else w, H * 2)
    wall.crop(box).save(part + ".wall.png")
    subprocess.run([*args, "scale=2", "wall=" + part + ".wall.png"], check=True)
    painted = Image.open(part).convert("RGB").crop((0, 0, box[2] - box[0], box[3] - box[1]))
    # The program stretches the wallpaper a little differently, so only the bar and what is open above it are taken.
    change = np.abs(np.asarray(painted).astype(int) - np.asarray(wall.crop(box)).astype(int)).max(2) > 40
    low = painted.height - 130
    mask = Image.new("L", painted.size)
    ImageDraw.Draw(mask).rectangle((0, low, *painted.size), 255)
    if name in ("left", "right"):
        mask = Image.new("L", painted.size, 255)
    elif change[:low - 10].any():
        rows, columns = np.where(change[:low - 10].any(1))[0], np.where(change[:low - 10].any(0))[0]
        ImageDraw.Draw(mask).rectangle((columns[0] - 50, max(40, rows[0] - 20), columns[-1] + 50, low), 255)
    wall.paste(painted, box[:2], mask.filter(ImageFilter.GaussianBlur(14)))
    wall.save(to)
    os.remove(part), os.remove(part + ".wall.png")


def prepare():
    os.makedirs(WORK, exist_ok=True)
    if not os.path.exists(os.path.join(WORK, "wall.png")):
        wallpaper().save(os.path.join(WORK, "wall.png"))
    jobs = [("bar", []), ("home", ["open=home"]), ("start", ["open=start"]), ("memory", ["open=widget-memory"]), ("clips", ["open=clips"])]
    jobs += [(f"start{i}", ["open=search:" + t]) for i, t in enumerate(TYPED) if t]
    jobs += [(e, [f'set=bar.edge="{e}"']) for e in ("left", "right")]
    for name, view in jobs:
        paint(name, view)


# ---- drawing ----

@lru_cache(None)
def pic(name):
    path = os.path.join(PICS, name) if name.endswith(".png") else os.path.join(WORK, name + ".png")
    return Image.open(path).convert("RGBA" if name == "logo.png" else "RGB")


def logo(img, middle, size, seen, soft):
    at, much = (middle[0] - size // 2, middle[1] - size // 2), soft * 3
    mark = pic("logo.png").resize((size, size), Image.LANCZOS)
    a = mark.split()[3].point(lambda a: int(a * clamp(seen)))
    under = Image.new("L", (size + much * 2,) * 2)
    under.paste(a, (much, much))
    img.paste((2, 8, 24), (at[0] - much, at[1] - much + 14), under.filter(ImageFilter.GaussianBlur(soft)).point(lambda a: a * 0.5))
    img.paste(mark, at, a)


@lru_cache(None)
def font(size, style="Semibold Display"):
    f = ImageFont.truetype("C:/Windows/Fonts/SegUIVar.ttf", size)
    f.set_variation_by_name(style)
    return f


def clamp(x, a=0.0, b=1.0):
    return max(a, min(b, x))


def spring(t, speed=7.5):
    """From 0 to 1 and never back: like the movements of the program."""
    return 0.0 if t <= 0 else 1 - (1 + speed * t) * math.exp(-speed * t)


def smooth(t):
    t = clamp(t)
    return t * t * (3 - 2 * t)


def mix(a, b, t):
    return tuple(x + (y - x) * t for x, y in zip(a, b)) if isinstance(a, tuple) else a + (b - a) * t


def camera(img, at, zoom):
    """A part of a picture that is twice as large as the film. `at`: its middle, in points of the film."""
    w, h = W * 2 / zoom, H * 2 / zoom
    x, y = clamp(at[0] * 2 - w / 2, 0, W * 2 - w), clamp(at[1] * 2 - h / 2, 0, H * 2 - h)
    return img.resize((W, H), Image.BICUBIC if zoom > 1.9 else Image.LANCZOS if zoom == 1 else Image.BILINEAR, (x, y, x + w, y + h), reducing_gap=None)


def squircle(size, r, scale=2):
    """A mask with round corners."""
    m = Image.new("L", (max(1, round(size[0] * scale)), max(1, round(size[1] * scale))))
    ImageDraw.Draw(m).rounded_rectangle((0, 0, m.width - 1, m.height - 1), r * scale, 255)
    return m


@lru_cache(64)
def shadow(w, h, r, blur, dark):
    m = Image.new("L", (w + blur * 6, h + blur * 6))
    ImageDraw.Draw(m).rounded_rectangle((blur * 3, blur * 3, blur * 3 + w, blur * 3 + h), r, int(255 * dark))
    return m.filter(ImageFilter.GaussianBlur(blur))


def words(img, text, at, size, t, out=None, colour=(255, 255, 255), style="Semibold Display", centre=False):
    """Lines that rise into place, a word at a time."""
    gone = smooth((t - out) / 0.3) if out else 0
    if t <= 0 or gone >= 1:
        return
    f = font(size, style)
    layer = Image.new("RGBA", img.size)
    d = ImageDraw.Draw(layer)
    k = 0
    for n, line in enumerate(text.split("\n")):
        x = at[0] - (f.getlength(line) / 2 if centre else 0)
        for word in line.split(" "):
            p = spring(t - 0.07 * k, 8)
            if p > 0.001:
                d.text((x, at[1] + n * size * 1.16 + (1 - p) * size * 0.45), word, font=f, fill=(*colour, int(255 * min(1, p * 1.1) * (1 - gone))))
            x += f.getlength(word + " ")
            k += 1
    soft = layer.split()[3].filter(ImageFilter.GaussianBlur(14)).point(lambda a: a * 0.55)
    img.paste((4, 10, 24), (0, 0), soft)
    img.paste(layer, (0, 0), layer)


def grow(before, after, a, b, t, r=(19, 16)):
    """A panel grows out of an island. `a` and `b` are where they lie on the screen."""
    p = spring(t, 8.5)
    if p <= 0:
        return before
    if p > 0.999:
        return after
    x, y, w, h = mix(a, b, p)
    img = before.copy()
    size = (max(2, round(w * 2)), max(2, round(h * 2)))
    inside = after.resize(size, Image.BILINEAR, tuple(2 * v for v in (b[0], b[1], b[0] + b[2], b[1] + b[3])))
    veil = 1 - smooth((t - 0.10) / 0.25)
    if veil > 0:
        inside = Image.blend(inside, Image.new("RGB", size, (30, 38, 54)), veil)
    s = shadow(size[0], size[1], 32, 30, 0.45)
    img.paste((2, 6, 16), (round(x * 2) - 90, round(y * 2) - 74), s)
    img.paste(inside, (round(x * 2), round(y * 2)), squircle((w, h), mix(r[0], r[1], p)).resize(size))
    ImageDraw.Draw(img).rounded_rectangle((x * 2, y * 2, x * 2 + size[0] - 1, y * 2 + size[1] - 1), 32, outline=(76, 88, 108), width=2)
    return img


def pointer(img, at, pressed=0.0, alpha=1.0):
    """The arrow of Windows, near enough."""
    k = 1.5 - 0.18 * pressed
    shape = [(0, 0), (0, 17), (4, 13.4), (6.6, 19.4), (9.4, 18.2), (6.8, 12.4), (12, 12)]
    layer = Image.new("RGBA", (80, 80))
    d = ImageDraw.Draw(layer)
    big = [((x * k + 6) * 2, (y * k + 6) * 2) for x, y in shape]
    d.polygon(big, fill=(255, 255, 255, 255), outline=(20, 24, 32, 255))
    d.line(big + big[:1], fill=(20, 24, 32, 255), width=3, joint="curve")
    layer = layer.resize((40, 40), Image.LANCZOS)
    layer.putalpha(layer.split()[3].point(lambda a: int(a * alpha)))
    img.paste(layer, (round(at[0]) - 6, round(at[1]) - 6), layer)


def window(img, shot, at, scale, alpha=1.0):
    """A window with files, with its round corners and shadow."""
    if alpha <= 0:
        return
    w, h = round(shot.width * scale), round(shot.height * scale)
    x, y = round(at[0] - w / 2), round(at[1] - h / 2)
    img.paste((0, 4, 14), (x - 120, y - 96), shadow(w, h, 12, 40, 0.62 * round(alpha, 2)))
    img.paste(shot.resize((w, h), Image.LANCZOS if scale != 1 else Image.NEAREST), (x, y), corner(w, h, round(alpha, 2)))


@lru_cache(64)
def corner(w, h, alpha):
    return squircle((w, h), 9).resize((w, h), Image.LANCZOS).point(lambda a: int(a * alpha))


# ---- the scenes: each gets its own time and gives a picture ----

PILL = (1065, 1027, 144, 44)
HOME = (910, 220, 454, 795)
START = (925, 414, 638, 603)
MEMORY = (473, 555, 340, 464)
CLIPS = (738, 452, 800, 564)


def title(t, _):
    img = camera(pic("wall"), (960, 540), 1.10 - 0.02 * t)
    p = spring(t - 0.25, 7)
    if p > 0.001:
        logo(img, (960, 362), round(190 * (0.55 + 0.45 * p)), p * 1.3, 22)
    words(img, "Edgewise", (960, 478), 128, t - 0.55, centre=True)
    words(img, "A quieter shell for Windows 11", (960, 652), 44, t - 0.95, colour=(206, 224, 248), style="Regular Display", centre=True)
    return img


def bar(t, _):
    p = smooth((t - 0.1) / 2.6)
    img = camera(pic("bar"), (mix(520, 1400, p), 1000), mix(2.0, 1.75, p))
    words(img, "One bar. Soft squares.", (960, 300), 92, t - 0.15, centre=True)
    words(img, "It looks like a part of Windows.", (960, 430), 44, t - 0.55, colour=(206, 224, 248), style="Regular Display", centre=True)
    return img


def home(t, _):
    screen = grow(pic("bar"), pic("home"), PILL, HOME, t - 0.75)
    z = mix(1.28, 1.0, smooth(t / 1.5))
    img = camera(screen, (mix(1130, 960, smooth(t / 1.5)), mix(900, 540, smooth(t / 1.5))), z)
    words(img, "Everything grows\nout of one pill.", (130, 330), 84, t - 0.9)
    words(img, "Music, timers, clipboard, calendar.", (134, 548), 38, t - 1.3, colour=(206, 224, 248), style="Regular Display")
    if t < 1.15:
        q = smooth(t / 0.62)
        x, y, k = mix(1430, 1140, q), mix(1000, 1052, q), z
        cx, cy = mix(1130, 960, smooth(t / 1.5)), mix(900, 540, smooth(t / 1.5))
        cy, cx = clamp(cy, H / 2 / k, H - H / 2 / k), clamp(cx, W / 2 / k, W - W / 2 / k)
        pointer(img, ((x - cx) * k + W / 2, (y - cy) * k + H / 2), pressed=clamp(1 - abs(t - 0.74) / 0.08), alpha=1 - smooth((t - 0.9) / 0.25))
    return img


def start(t, _):
    n = int(clamp((t - 1.0) / 0.13 + 1, 0, len(TYPED) - 1)) if t >= 1.0 else 0
    screen = grow(pic("bar"), pic("start"), (1230, 1030, 30, 40), START, t - 0.2) if n == 0 else pic(f"start{n}")
    z = mix(1.0, 1.10, smooth((t - 0.8) / 2.5))
    img = camera(screen, (mix(960, 1040, smooth((t - 0.8) / 2.5)), mix(540, 620, smooth((t - 0.8) / 2.5))), z)
    words(img, "Just type it.", (130, 330), 92, t - 0.35)
    words(img, "Apps, files, sums, timers.\nA typo does no harm.", (134, 458), 38, t - 0.75, colour=(206, 224, 248), style="Regular Display")
    return img


def files(t, _):
    img = camera(pic("wall"), (960, 540), 1.04 + 0.01 * t)
    searching = t >= 3.35
    k = int(clamp((t - 3.35) / 0.14, 0, 5))
    shot = pic(f"files-{k}") if searching else pic("files.png")
    p = spring(t - 0.05, 7)
    near = smooth((t - 1.1) / 0.9) * (1 - smooth((t - 2.75) / 0.6))
    scale = mix(0.94 + 0.06 * p, 1.5, near)
    at = mix((1245, 560), (1480, 690), near)
    window(img, shot, (at[0], at[1] + (1 - p) * 60), scale, clamp(p * 1.2))
    if t < 3.1:
        words(img, "Files, with\nthe size of\nfolders.", (96, 300), 84, t - 0.3, out=2.6)
        words(img, "Looks and works like\nthe File Explorer.", (100, 612), 36, t - 0.7, out=2.2, colour=(206, 224, 248), style="Regular Display")
    words(img, "A million\nnames in\nmilliseconds.", (96, 300), 84, t - 3.2)
    words(img, "From an index of its own.", (100, 612), 36, t - 3.6, colour=(206, 224, 248), style="Regular Display")
    return img


def peek(t, _):
    img = camera(pic("wall"), (960, 540), 1.09 + 0.01 * t)
    window(img, pic("files.png"), (1245, 560), 1)
    img = Image.blend(img, Image.new("RGB", (W, H), (4, 8, 18)), 0.35 * smooth(t / 0.4))
    # One after the other, as with the arrow keys.
    k = min(2, int(max(0, t - 0.35) / 0.85))
    for n in (k - 1, k):
        since = t - 0.35 - 0.85 * n
        if n < 0 or since <= 0:
            continue
        p = spring(since, 10)
        window(img, pic(f"peek-{n}"), (1245, 560 + (1 - p) * 24), (0.92 + 0.08 * p) * (0.84, 0.84, 1)[n], clamp(since / 0.12) if n == k else 1 - smooth((since - 0.85) / 0.16))
    words(img, "A quick look.", (96, 300), 84, t - 0.15)
    words(img, "Alt+Space shows the file:\npictures, films, music, PDF,\nslides and documents.", (100, 430), 36, t - 0.5, colour=(206, 224, 248), style="Regular Display")
    return img


def screens(t, _):
    img = camera(pic("wall"), (960, 540), 1.5).filter(ImageFilter.GaussianBlur(18))
    img = Image.blend(img, Image.new("RGB", (W, H), (6, 12, 28)), 0.45)
    w, h = 820, 461
    p = spring(t - 0.05, 7)
    for side, name in ((-1, "left"), (1, "right")):
        x = W / 2 + side * (w / 2 + 14 + (1 - p) * 120)
        slide = spring(t - 0.55, 6)
        mine = pic(name).resize((w, h), Image.LANCZOS, reducing_gap=3)
        plain = pic("wall").resize((w, h), Image.BILINEAR, reducing_gap=2)
        # The bar comes in from the outside.
        shift = round((1 - slide) * 90)
        strip = mine.crop((0, 0, 84, h) if side < 0 else (w - 84, 0, w, h))
        plain.paste(strip, (-shift, 0) if side < 0 else (w - 84 + shift, 0)) if slide < 0.995 else plain.paste(mine)
        frame = Image.new("RGB", (w + 20, h + 20), (22, 26, 34))
        frame.paste(plain, (10, 10), corner(w, h, 1.0))
        img.paste((0, 2, 8), (round(x - w / 2) - 130, 400 - 106), shadow(w + 20, h + 20, 18, 40, 0.6))
        img.paste(frame, (round(x - w / 2) - 10, 390), corner(w + 20, h + 20, 1.0))
    words(img, "Two screens? Bars on the outside.", (960, 170), 80, t - 0.2, centre=True)
    words(img, "Nothing in the way where they meet.", (960, 920), 40, t - 0.7, colour=(206, 224, 248), style="Regular Display", centre=True)
    return img


def memory(t, _):
    screen = grow(pic("bar"), pic("memory"), (572, 1030, 140, 40), MEMORY, t - 0.1)
    img = camera(screen, (mix(900, 850, smooth(t / 2.5)), mix(600, 640, smooth(t / 2.5))), mix(1.3, 1.42, smooth(t / 2.5)))
    words(img, "Memory, cleaned\nwith one click.", (1010, 330), 80, t - 0.3)
    words(img, "Only when you ask for it.", (1014, 540), 38, t - 0.7, colour=(206, 224, 248), style="Regular Display")
    return img


def stream(t, _):
    w, h = 860, 484
    img = camera(pic("wall"), (960, 540), 1.5).filter(ImageFilter.GaussianBlur(18))
    img = Image.blend(img, Image.new("RGB", (W, H), (6, 12, 28)), 0.5)
    p = spring(t - 0.05, 7)
    yours = grow(pic("bar"), pic("clips"), PILL, CLIPS, t - 0.6)
    for side, screen, label, colour in ((-1, yours, "What you see", (206, 224, 248)), (1, None, "What your stream sees", (255, 120, 120))):
        x = W / 2 + side * (w / 2 + 20 + (1 - p) * 120)
        if screen is None:
            screen = pic("bar") if t < 0.6 else pic("wall")
        part = screen.resize((w, h), Image.LANCZOS, (480, 270, 3840, 2160), reducing_gap=3)
        frame = Image.new("RGB", (w + 20, h + 20), (22, 26, 34))
        frame.paste(part, (10, 10), corner(w, h, 1.0))
        img.paste((0, 2, 8), (round(x - w / 2) - 130, 400 - 106), shadow(w + 20, h + 20, 18, 40, 0.6))
        img.paste(frame, (round(x - w / 2) - 10, 390), corner(w + 20, h + 20, 1.0))
        words(img, label, (x, 920), 40, t - 0.5, colour=colour, style="Regular Display", centre=True)
    words(img, "Stream mode hides what you copied.", (960, 170), 78, t - 0.2, centre=True)
    words(img, "In Discord, OBS and every recording.", (960, 284), 40, t - 0.7, colour=(206, 224, 248), style="Regular Display", centre=True)
    return img


def end(t, _):
    img = camera(pic("wall"), (960, 540), 1.04 + 0.012 * t)
    p = spring(t - 0.05, 7)
    logo(img, (960, 342), round(150 * (0.6 + 0.4 * p)), p * 1.3, 20)
    words(img, "Edgewise", (960, 440), 112, t - 0.2, centre=True)
    words(img, "Free and open source", (960, 594), 42, t - 0.45, colour=(206, 224, 248), style="Regular Display", centre=True)
    words(img, "github.com/0x10e/edgewise", (960, 676), 50, t - 0.65, centre=True)
    words(img, "Based on Smooth by fursonek", (960, 980), 26, t - 0.9, colour=(150, 176, 214), style="Regular Display", centre=True)
    return img


SCENES = [(beats * BEAT, f) for beats, f in ((0, title), (4, bar), (8, home), (13, start), (18, files), (26, peek), (31, screens), (35, memory), (39, stream), (44, end))]


def frame(n):
    t = n / FPS
    k = max(i for i, s in enumerate(SCENES) if s[0] <= t + 1e-6)
    img = SCENES[k][1](t - SCENES[k][0], t)
    # The one before goes on for a moment while it fades.
    since = t - SCENES[k][0]
    if k and since < 0.28:
        img = Image.blend(SCENES[k - 1][1](t - SCENES[k - 1][0], t), img, smooth(since / 0.28))
    dark = max(1 - t / 0.5, (t - LONG + 0.8) / 0.75)
    if dark > 0:
        img = Image.blend(img, Image.new("RGB", (W, H), (4, 8, 18)), clamp(dark))
    return img


def raw(n):
    return frame(n).tobytes()


if __name__ == "__main__":
    prepare()
    out = sys.argv[1]
    if len(sys.argv) > 2:
        all_ = [frame(round(float(t) * FPS)).resize((960, 540), Image.LANCZOS) for t in sys.argv[2:]]
        sheet = Image.new("RGB", (960 * min(2, len(all_)), 540 * ((len(all_) + 1) // 2)))
        for i, f in enumerate(all_):
            sheet.paste(f, (i % 2 * 960, i // 2 * 540))
        sheet.save(out)
        sys.exit()
    from imageio_ffmpeg import get_ffmpeg_exe
    sound = os.path.join(WORK, "music.wav")
    subprocess.run([sys.executable, os.path.join(ROOT, "film", "music.py"), sound], check=True)
    to = subprocess.Popen([get_ffmpeg_exe(), "-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", f"{W}x{H}", "-r", str(FPS), "-i", "-", "-i", sound,
                           "-af", "loudnorm=I=-16:TP=-1.5", "-ar", "48000", "-c:v", "libx264", "-preset", "slow", "-crf", "17", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart", "-shortest", out], stdin=subprocess.PIPE)
    with ProcessPoolExecutor(4) as pool:
        # A few at a time: a picture takes 6 MB, and all of them would not fit in the memory.
        for n in range(0, int(LONG * FPS), 40):
            for f in pool.map(raw, range(n, min(n + 40, int(LONG * FPS))), chunksize=5):
                to.stdin.write(f)
    to.stdin.close()
    sys.exit(to.wait())
