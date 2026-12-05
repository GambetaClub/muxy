import base64
import os
import select
import struct
import sys
import termios
import tty
import zlib

MARKERS = ((2, 3), (10, 23))
ICON_ROW = 5
ICONS = {"U+F074": "\uf074", "U+F10C": "\uf10c", "U+F418": "\uf418"}
MISSING = "\U0010fffd"
ICON_COLS = range(3, 3 + 4 * (len(ICONS) + 1), 4)
DIRECT = (4, 3, 1, (255, 0, 0))
PLACEHOLDER = (7, 3, 2, (0, 0, 255))
IMAGE_CELLS = (4, 2)
QUERY_REPLY = "kitty-query-reply: "
DIACRITICS = "\u0305\u030d\u030e\u0310"


def png(width, height, rgb_rows):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    raw = b"".join(b"\0" + bytes(c for px in row for c in px) for row in rgb_rows)
    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")


def at(row, col, text):
    return f"\x1b[{row};{col}H{text}"


def markers():
    return "".join(at(r, c, "\x1b[38;2;0;255;0m\u2588\x1b[0m") for r, c in MARKERS)


def draw_icons():
    glyphs = list(ICONS.values()) + [MISSING]
    sys.stdout.write("\x1b[2J" + markers() + "".join(at(ICON_ROW, c, g) for c, g in zip(ICON_COLS, glyphs)) + at(12, 1, ""))


def kitty(control, payload=b""):
    return f"\x1b_G{control};{base64.b64encode(payload).decode()}\x1b\\"


def solid(colour):
    return png(8, 8, [[colour] * 8] * 8)


def draw_kitty(placement_id):
    cols, rows = IMAGE_CELLS
    row, col, image_id, colour = DIRECT
    out = "\x1b[2J" + markers() + at(row, col, kitty(f"a=T,f=100,i={image_id},c={cols},r={rows},C=1,q=2", solid(colour)))
    row, col, image_id, colour = PLACEHOLDER
    out += kitty(f"a=t,f=100,i={image_id},q=2", solid(colour))
    out += kitty(f"a=p,U=1,i={placement_id},c={cols},r={rows},q=2")
    for r in range(rows):
        cells = "".join("\U0010eeee" + DIACRITICS[r] + DIACRITICS[c] for c in range(cols))
        out += at(row + r, col, f"\x1b[38;5;{image_id}m{cells}\x1b[0m")
    sys.stdout.write(out + at(12, 1, ""))
    sys.stdout.flush()
    fd = sys.stdin.fileno()
    saved = termios.tcgetattr(fd)
    tty.setraw(fd)
    reply = b""
    try:
        os.write(sys.stdout.fileno(), kitty("a=q,i=31,s=1,v=1,t=d,f=24", b"\0\0\0").encode())
        while not reply.endswith(b"\x1b\\") and select.select([fd], [], [], 2)[0]:
            reply += os.read(fd, 256)
    finally:
        termios.tcsetattr(fd, termios.TCSADRAIN, saved)
    text = reply.decode(errors="replace").removeprefix("\x1b_G").removesuffix("\x1b\\")
    print(QUERY_REPLY + (text or "none"))


def read_bmp(path):
    data = open(path, "rb").read()
    offset, = struct.unpack_from("<I", data, 10)
    width, height, _, bpp = struct.unpack_from("<iiHH", data, 18)
    assert bpp == 32, f"expected a 32-bit BMP, got {bpp}"
    rows = [data[offset + y * width * 4: offset + (y + 1) * width * 4] for y in range(abs(height))]
    return rows[::-1] if height > 0 else rows


def blobs(image, wanted):
    hits = {(x // 4, y) for y, row in enumerate(image) for x in range(0, len(row), 4) if wanted(row[x + 2], row[x + 1], row[x])}
    found = []
    while hits:
        todo, blob = [hits.pop()], []
        while todo:
            x, y = todo.pop()
            blob.append((x, y))
            for n in ((x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)):
                if n in hits:
                    hits.remove(n)
                    todo.append(n)
        if len(blob) > 16:
            found.append((min(x for x, _ in blob), min(y for _, y in blob)))
    return found


def grid(image):
    green = blobs(image, lambda r, g, b: g > 200 and r < 150 and b < 150)
    if len(green) != 2:
        return None
    (r1, c1), (r2, c2) = MARKERS
    a, b = sorted(green, key=lambda g: g[1])
    cw, ch = (b[0] - a[0]) / (c2 - c1), (b[1] - a[1]) / (r2 - r1)
    return lambda row, col, w=1, h=1: (round(a[0] + (col - c1) * cw), round(a[1] + (row - r1) * ch), round(w * cw), round(h * ch))


def crop(image, box):
    x, y, w, h = box
    return [[(row[i + 2], row[i + 1], row[i]) for i in range(x * 4, (x + w) * 4, 4)] for row in image[y:y + h]]


def save(path, pixels):
    open(path, "wb").write(png(len(pixels[0]), len(pixels), pixels))


def difference(a, b):
    total = sum(abs(p - q) for ra, rb in zip(a, b) for pa, pb in zip(ra, rb) for p, q in zip(pa, pb))
    return total / (len(a) * len(a[0]) * 3)


def judge_icons(image, cell, out):
    crops = {name: crop(image, cell(ICON_ROW, c - 1, 3)) for name, c in zip(list(ICONS) + ["missing"], ICON_COLS)}
    for name, pixels in crops.items():
        save(os.path.join(out, f"cell-{name}.png"), pixels)
    missing = crops.pop("missing")
    if difference(missing, [[missing[0][0]] * len(missing[0])] * len(missing)) < 2:
        return False, "the missing-glyph cell is blank, the test line did not render"
    same = [name for name, pixels in crops.items() if difference(pixels, missing) < 2]
    if same:
        return False, f"{', '.join(same)} render as the missing-glyph box"
    return True, f"{', '.join(crops)} each differ from the missing-glyph box"


def judge_kitty(image, cell, out):
    cols, rows = IMAGE_CELLS
    failed = []
    for name, (row, col, _, colour) in (("direct", DIRECT), ("placeholder", PLACEHOLDER)):
        x, y, w, h = cell(row, col, cols, rows)
        inner = crop(image, (x + w // 8, y + h // 8, w * 3 // 4, h * 3 // 4))
        save(os.path.join(out, f"image-{name}.png"), crop(image, (x, y, w, h)))
        close = sum(all(abs(p - q) < 60 for p, q in zip(px, colour)) for r in inner for px in r)
        share = close / (len(inner) * len(inner[0]))
        if share < 0.9:
            failed.append(f"{name} image covers {share:.0%} of its cells")
    if failed:
        return False, "; ".join(failed)
    return True, "direct and placeholder images fill their cells"


def judge(kind, bmp, out):
    image = read_bmp(bmp)
    cell = grid(image)
    if cell is None:
        print("markers not found")
        return 2
    ok, reason = (judge_icons if kind == "icons" else judge_kitty)(image, cell, out)
    print(reason)
    return 0 if ok else 1


if __name__ == "__main__":
    command, args = sys.argv[1], sys.argv[2:]
    if command == "draw-icons":
        draw_icons()
    elif command == "draw-kitty":
        draw_kitty(int(args[0]) if args else PLACEHOLDER[2])
    elif command == "judge":
        sys.exit(judge(*args))
    else:
        sys.exit(f"unknown command {command}")
