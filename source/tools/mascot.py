"""Renders the TinyMix blob (same geometry as the in-app GDI+ drawing) to PNG previews and app.ico."""
import io, struct, sys
from PIL import Image, ImageDraw

SS = 16  # supersampling factor


def bez(p0, p1, p2, p3, n=48):
    pts = []
    for i in range(n + 1):
        t = i / n
        u = 1 - t
        pts.append((u**3 * p0[0] + 3 * u * u * t * p1[0] + 3 * u * t * t * p2[0] + t**3 * p3[0],
                    u**3 * p0[1] + 3 * u * u * t * p1[1] + 3 * u * t * t * p2[1] + t**3 * p3[1]))
    return pts


BODY = [((16, 74), (14, 46), (31, 32), (50, 32)),
        ((50, 32), (69, 32), (86, 46), (84, 74)),
        ((84, 74), (83, 88), (69, 91), (50, 91)),
        ((50, 91), (31, 91), (17, 88), (16, 74))]


def render(px, eyes="open", box=(4, 14, 96)):
    """box = (x0, y0, size) of the 100-unit design region shown."""
    x0, y0, size = box
    S = px * SS
    k = S / size

    def T(p):
        return ((p[0] - x0) * k, (p[1] - y0) * k)

    img = Image.new("RGBA", (S, S), (0, 0, 0, 0))

    # body with vertical gradient
    poly = []
    for seg in BODY:
        poly += [T(p) for p in bez(*seg)]
    mask = Image.new("L", (S, S), 0)
    ImageDraw.Draw(mask).polygon(poly, fill=255)
    grad = Image.new("RGBA", (S, S))
    gd = ImageDraw.Draw(grad)
    top, bot = (0xCD, 0xBB, 0xFF), (0x8B, 0x68, 0xF2)
    ya, yb = T((0, 32))[1], T((0, 91))[1]
    for y in range(S):
        t = min(1, max(0, (y - ya) / (yb - ya)))
        gd.line([(0, y), (S, y)], fill=tuple(int(a + (b - a) * t) for a, b in zip(top, bot)) + (255,))
    img.paste(grad, (0, 0), mask)

    d = ImageDraw.Draw(img)
    # blush
    blush = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    bd = ImageDraw.Draw(blush)
    for cx in (31, 69):
        a, b = T((cx - 5, 67.5)), T((cx + 5, 72.5))
        bd.ellipse([a, b], fill=(0xFF, 0x8F, 0xBF, 160))
    img = Image.alpha_composite(img, blush)
    d = ImageDraw.Draw(img)

    # headphone band: arc of circle centre (50,62) r 40, from 195deg sweeping 150deg (clockwise, y down)
    bw = 6 * k
    a, b = T((10, 22)), T((90, 102))
    d.arc([a, b], 195, 345, fill=(0xF3, 0xF1, 0xF8, 255), width=int(bw))
    # cups
    for cx in (13, 87):
        a, b = T((cx - 7, 49)), T((cx + 7, 73))
        d.rounded_rectangle([a, b], radius=6 * k, fill=(0xC8, 0xC1, 0xDA, 255))  # cushion
        sh = 3 * k if cx < 50 else -3 * k
        a2, b2 = ((a[0], a[1]), (b[0] - sh, b[1])) if cx < 50 else ((a[0] - sh, a[1]), b)
        d.rounded_rectangle([a2, b2], radius=6 * k, fill=(0xFA, 0xF9, 0xFD, 255))

    ink = (0x2B, 0x22, 0x40, 255)
    if eyes == "open":
        for cx in (40, 60):
            a, b = T((cx - 3.6, 63 - 3.6)), T((cx + 3.6, 63 + 3.6))
            d.ellipse([a, b], fill=ink)
    else:  # closed: little downward arcs
        for cx in (40, 60):
            a, b = T((cx - 4, 60)), T((cx + 4, 66))
            d.arc([a, b], 20, 160, fill=ink, width=int(2.2 * k))
    # smile
    a, b = T((45, 63)), T((55, 71))
    d.arc([a, b], 25, 155, fill=ink, width=int(2.4 * k))

    return img.resize((px, px), Image.LANCZOS)


def write_ico(path, images):
    entries, data = [], []
    off = 6 + 16 * len(images)
    for im in images:  # PNG-compressed entries (supported since Vista) keep the exe small
        w = im.size[0]
        buf = io.BytesIO()
        im.save(buf, "PNG", optimize=True)
        blob = buf.getvalue()
        entries.append(struct.pack("<BBBBHHII", w % 256, w % 256, 0, 0, 1, 32, len(blob), off))
        data.append(blob)
        off += len(blob)
    with open(path, "wb") as f:
        f.write(struct.pack("<HHH", 0, 1, len(images)) + b"".join(entries) + b"".join(data))


if __name__ == "__main__":
    out = sys.argv[1]
    write_ico(f"{out}/app.ico", [render(s) for s in (16, 20, 24, 32, 48)])
    # preview sheet on the app's dark background
    sheet = Image.new("RGBA", (760, 300), (0x2A, 0x29, 0x2F, 255))
    sheet.alpha_composite(render(240), (20, 30))
    sheet.alpha_composite(render(240, eyes="closed"), (280, 30))
    x = 560
    for s in (48, 32, 24, 16):
        sheet.alpha_composite(render(s), (x, 150 - s // 2))
        x += s + 18
    sheet.convert("RGB").save(f"{out}/mascot_preview.png")
