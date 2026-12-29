"""LibreTRV's mark, wordmark, icon and banner, as vectors:

    python3 assets/draw.py        (shapely, fonttools, resvg-py, pillow)

writes brand/*.svg, and from them the icon.png, icon.ico and banner.png that the launcher holds. There is one mark, one
lockup beside it and one below it; everything else is made of these.
"""
import io
import itertools
import math
import struct
from pathlib import Path

import resvg_py
from fontTools.pens.boundsPen import BoundsPen
from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.ttLib import TTFont
from PIL import Image
from shapely.geometry import Polygon
from shapely.ops import unary_union

HERE = Path(__file__).parent
SLATE, SILVER = '#0F242B', '#F2F6F7'
# Three values a colour: lit from above, half lit on the left, dark on the right.
GOLD = {'top': '#FFD65C', 'left': '#F0A51E', 'right': '#B56D12'}
TEAL = {'top': '#86F3E8', 'left': '#26C6B8', 'right': '#0F8580'}
LETTERS, LETTERS_ON_PAPER = '#FFC845', '#C0770F'

# Isometric space: x to the lower right, z to the lower left, y up.
COS, SIN = math.cos(math.pi / 6), 0.5
NEXT = {'top': (0, 1, 0), 'left': (0, 0, 1), 'right': (1, 0, 0)}

def plus(a, b): return tuple(i + j for i, j in zip(a, b))
def flat(x, y, z): return (x - z) * COS, (x + z) * SIN - y

def faces(at):
    x, y, z = at
    return {'top': [flat(x, y + 1, z), flat(x + 1, y + 1, z), flat(x + 1, y + 1, z + 1), flat(x, y + 1, z + 1)],
            'left': [flat(x, y, z + 1), flat(x + 1, y, z + 1), flat(x + 1, y + 1, z + 1), flat(x, y + 1, z + 1)],
            'right': [flat(x + 1, y, z), flat(x + 1, y + 1, z), flat(x + 1, y + 1, z + 1), flat(x + 1, y, z + 1)]}

def planes(voxels, moved=(0, 0, 0)):
    """What is seen of a body: one shape a plane, without a line inside it."""
    voxels = set(voxels); seen = {side: [] for side in NEXT}; before = Polygon()
    for voxel in sorted(voxels, key=sum, reverse=True):
        sides = {side: Polygon(shape) for side, shape in faces(plus(voxel, moved)).items()}
        for side, shape in sides.items():
            if plus(voxel, NEXT[side]) not in voxels: seen[side].append(shape.difference(before).buffer(1e-7))
        before = before.union(unary_union(list(sides.values())).buffer(1e-7))
    return {side: unary_union(parts).buffer(-1e-7) for side, parts in seen.items()}

def outline(shape, k, x, y):
    out = ''
    for part in getattr(shape, 'geoms', [shape]):
        if part.geom_type != 'Polygon' or part.area < 1e-5: continue
        for ring in [part.simplify(1e-5).exterior, *part.simplify(1e-5).interiors]:
            out += 'M' + 'L'.join(f'{px * k + x:.2f} {py * k + y:.2f}' for px, py in list(ring.coords)[:-1]) + 'Z'
    return out

def body(voxels, tones, k, x, y, moved=(0, 0, 0)):
    parts = planes(voxels, moved); under = unary_union([p.buffer(1e-6) for p in parts.values()])
    # The whole of it lies under its planes, so that nothing shines through where they meet.
    out = f'<path fill="{tones["left"]}" d="{outline(under, k, x, y)}"/>'
    return out + ''.join(f'<path fill="{tones[side]}" d="{outline(parts[side], k, x, y)}"/>' for side in ('top', 'right'))

# The mark: a core of 3 by 3 by 3, three of its voxels drawn out along the three axes, one of them teal.
OUT = 1.3
MODULES = [((0, 2, 0), (0, OUT, 0), TEAL), ((2, 0, 0), (OUT, 0, 0), GOLD), ((0, 0, 2), (0, 0, OUT), GOLD)]
CORE = [v for v in itertools.product(range(3), repeat=3) if v not in [at for at, _, _ in MODULES]]
WIDE, ABOVE, BELOW = 2 * (3 + OUT) * COS, 3 + OUT, 3.0

def mark(k, x, y):
    """The mark with the near corner of its core at `x`, `y`, a voxel's edge `k` long."""
    return ''.join(body([at], tones, k, x, y, moved) for at, moved, tones in MODULES) + body(CORE, GOLD, k, x, y)

FONTS = {name: TTFont(HERE / f'fonts/ChakraPetch-{name}.ttf') for name in ('Medium', 'Bold')}

def write(name, words, x, base, high):
    """`words` from `x` on, the capitals `high`: the path and where it ends."""
    font = FONTS[name]; glyphs, names = font.getGlyphSet(), font.getBestCmap(); out = ''
    def bounds(c): pen = BoundsPen(glyphs); glyphs[names[ord(c)]].draw(pen); return pen.bounds
    k = high / bounds('T')[3]; x -= bounds(words[0])[0] * k
    for c in words:
        pen = SVGPathPen(glyphs, lambda v: f'{v:.2f}'.rstrip('0').rstrip('.'))
        glyphs[names[ord(c)]].draw(TransformPen(pen, (k, 0, 0, -k, x, base))); out += pen.getCommands()
        end = x + bounds(c)[2] * k; x += glyphs[names[ord(c)]].width * k
    return out, end

def wordmark(x, base, high, libre=SILVER, trv=LETTERS):
    """Libre, light, and TRV, bold, with room between them: nobody shall read LibreTV."""
    first, end = write('Medium', 'Libre', x, base, high); second, end = write('Bold', 'TRV', end + 0.24 * high, base, high)
    return f'<path fill="{libre}" d="{first}"/><path fill="{trv}" d="{second}"/>', end

def beside(x, middle, high, **colours):
    """The lockup in a line: the mark, then the wordmark, its capitals `high`, both about `middle`."""
    k = high * 1.85 / (ABOVE + BELOW); wide = WIDE * k
    words, end = wordmark(x + wide + 0.42 * high, middle + high / 2, high, **colours)
    return mark(k, x + wide / 2, middle + (ABOVE - BELOW) / 2 * k) + words, end

def below(x, top, wide):
    """The lockup for squares: the mark over the wordmark, `wide`, clear of each other."""
    _, end = wordmark(0, 0, 100); high = 100 * wide / end; k = 0.62 * wide / WIDE
    words, _ = wordmark(x, top + (ABOVE + BELOW) * k + 1.55 * high, high)
    return mark(k, x + wide / 2, top + ABOVE * k) + words, (ABOVE + BELOW) * k + 1.55 * high

def svg(wide, high, inside, ground=None):
    back = f'<rect width="{wide:g}" height="{high:g}" fill="{ground}"/>' if ground else ''
    return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {wide:g} {high:g}" width="{wide:g}" height="{high:g}">{back}{inside}</svg>\n'

def line(high=100, pad=20, **colours):
    tall = high * 1.85 + 2 * pad; inside, end = beside(pad, tall / 2, high, **colours)
    return svg(round(end + pad), round(tall), inside)

def square(n=512):
    _, tall = below(0, 0, n * 0.76); inside, _ = below(n * 0.12, (n - tall) / 2, n * 0.76)
    return svg(n, n, inside, SLATE)

def tile(n=512, part=0.75):
    """The icon: the mark alone, three quarters of the tile wide."""
    k = part * n / WIDE
    return svg(n, n, mark(k, n / 2, n / 2 + (ABOVE - BELOW) / 2 * k), SLATE)

def boxes(*all): return {v for box in all for v in itertools.product(*(range(*side) for side in box))}

# What the banner builds, back to front: a tower, and a portal on its steps. The last stone of each is on its way in.
TOWER = boxes(((12, 17), (0, 14), (-5, 0)), ((13, 16), (14, 17), (-4, -1)), ((14, 15), (17, 19), (-3, -2)))
STEPS = boxes(((0, 13), (0, 1), (0, 9)), ((1, 12), (1, 2), (1, 8)), ((2, 4), (2, 9), (3, 6)))
ARCH = boxes(((9, 11), (2, 9), (3, 6)), ((2, 11), (9, 11), (3, 6)), ((4, 9), (11, 12), (3, 6)))
LAST = [((14, 19, -3), GOLD), ((6, 12, 4), TEAL)]

def blueprint(k, x, y):
    """The building at `x`, `y`: solid near the ground and to the left, a drawing where it isn't built yet."""
    solid = {'top': '#2C5A66', 'left': '#1F4650', 'right': '#17363F'}; pen, floor = '#2E6370', '#1B3C46'
    put = lambda points: ' '.join(f'{px * k + x:.2f},{py * k + y:.2f}' for px, py in points); grid = ''
    for n in range(-40, 60, 2):
        for a, b in ((flat(n, 0, -40), flat(n, 0, 60)), (flat(-40, 0, n), flat(60, 0, n))):
            grid += f'M{a[0] * k + x:.1f} {a[1] * k + y:.1f}L{b[0] * k + x:.1f} {b[1] * k + y:.1f}'
    built = lambda v: v[1] + 0.55 * v[0] - 0.25 * v[2] < 10.5 + ((v[0] * 7 + v[1] * 5 + v[2] * 3) % 4) * 0.5
    everything = TOWER | STEPS | ARCH
    def part(voxels):
        out = ''
        for v in sorted(voxels, key=sum):
            for side, shape in faces(v).items():
                if plus(v, NEXT[side]) in everything: continue
                fill, edge, width = (solid[side], solid[side], 0.7) if built(v) else (SLATE, pen, 1)
                out += f'<polygon points="{put(shape)}" fill="{fill}" stroke="{edge}" stroke-width="{width}" stroke-linejoin="round"/>'
        return out
    gate = [flat(4, 2, 4.5), flat(9, 2, 4.5), flat(9, 9, 4.5), flat(4, 9, 4.5)]
    stones = [body([at], tones, k, x, y, (0, 0.35, 0)) for at, tones in LAST]
    return (f'<path d="{grid}" stroke="{floor}" stroke-width="1" fill="none"/>' + part(TOWER) + stones[0] + part(STEPS)
            + f'<polygon points="{put(gate)}" fill="url(#gate)"/>' + part(ARCH) + stones[1])

def banner(wide=1880, high=440, letters=0.2, start=0.075, site=0.735):
    k = high / 23; x, y = wide * site, high * 0.70; capitals = letters * high
    lockup, end = beside(start * wide, high / 2, capitals)
    fade = ('<defs><linearGradient id="in" x1="0" x2="1" y1="0" y2="0"><stop offset="0.40" stop-color="#000"/><stop offset="0.66" stop-color="#fff"/></linearGradient>'
            f'<mask id="side" maskUnits="userSpaceOnUse" x="0" y="0" width="{wide}" height="{high}"><rect width="{wide}" height="{high}" fill="url(#in)"/></mask>'
            '<linearGradient id="gate" x1="0" x2="0" y1="0" y2="1"><stop offset="0" stop-color="#26C6B8" stop-opacity="0.25"/><stop offset="1" stop-color="#86F3E8" stop-opacity="0.75"/></linearGradient></defs>')
    return svg(wide, high, f'{fade}<g mask="url(#side)">{blueprint(k, x, y)}</g>{lockup}', SLATE)

# The mark at 16 pixels, set by hand: at that size every pixel counts.
SMALL = """
................
.......tt.......
......lttr......
......llrr......
.....T.lr.T.....
...TTTT..TTTT...
...LTTTTTTTTR...
...LLLTTTTRRR...
...LLLLTTRRRR...
...LLLLLRRRRR...
.TT.LLLLRRRR.TT.
LTTR.LLLRRR.LTTR
LLRR.LLLRRR.LLRR
.LR...LLRR...LR.
.......LR.......
................
""".split()

def drawn(n):
    if n == 16:
        tones = {'.': SLATE, **{side[0].upper(): GOLD[side] for side in GOLD}, **{side[0]: TEAL[side] for side in TEAL}}
        im = Image.new('RGBA', (16, 16)); im.putdata([(*bytes.fromhex(tones[c][1:]), 255) for row in SMALL for c in row]); return im
    return picture(tile(n, 0.86 if n < 48 else 0.75))

def picture(text): return Image.open(io.BytesIO(bytes(resvg_py.svg_to_bytes(svg_string=text)))).convert('RGBA')

def icons():
    sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]; blobs = []
    for n in sizes:
        b = io.BytesIO(); drawn(n).save(b, 'PNG', optimize=True); blobs.append(b.getvalue())
    at = 6 + 16 * len(blobs); head = struct.pack('<HHH', 0, 1, len(blobs))
    for n, b in zip(sizes, blobs):
        head += struct.pack('<BBBBHHII', n % 256, n % 256, 0, 0, 1, 32, len(b), at); at += len(b)
    (HERE / 'icon.ico').write_bytes(head + b''.join(blobs)); (HERE / 'icon.png').write_bytes(blobs[-1])

if __name__ == '__main__':
    brand = HERE / 'brand'; brand.mkdir(exist_ok=True)
    drawings = {'mark': svg(200, 200, mark(23, 100, 100 + 0.65 * 23)), 'icon': tile(), 'lockup-on-dark': line(),
                'lockup-on-light': line(libre=SLATE, trv=LETTERS_ON_PAPER), 'stacked': square(), 'banner': banner(), 'social': banner(1280, 640, 0.115)}
    for name, text in drawings.items(): (brand / f'{name}.svg').write_text(text)
    # The launcher fills a part of its window with it and cuts what is too much off all sides alike.
    picture(banner(2000, 660, 0.15, 0.14, 0.70)).convert('RGB').save(HERE / 'banner.png', optimize=True)
    icons()
