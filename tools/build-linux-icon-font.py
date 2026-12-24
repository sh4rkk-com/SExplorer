#!/usr/bin/env python3
"""Builds src/assets/linux/explorer-icons.ttf.

SExplorer draws its toolbar with the code points of Segoe Fluent Icons, a font that only
ships with Windows. This picks the matching glyphs out of Microsoft's MIT licensed Fluent UI
System Icons and gives them the same code points, so the drawing code is shared.

usage: build-linux-icon-font.py FluentSystemIcons-Regular.ttf FluentSystemIcons-Regular.json out.ttf
"""
import json
import sys

from fontTools import subset
from fontTools.pens.boundsPen import BoundsPen
from fontTools.pens.recordingPen import RecordingPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import TTFont

# code point: (icon, design size, scale)
# A scale of design size / point size draws the icon pixel for pixel at that point size, which
# keeps its lines sharp: the window's buttons use 8, 10 and 12, the menus and the toolbar 16.
GLYPHS = {
    0xE72B: ("arrow_left", 16, 4 / 3), 0xE72A: ("arrow_right", 16, 4 / 3),
    0xE74A: ("arrow_up", 16, 4 / 3), 0xE72C: ("arrow_clockwise", 16, 4 / 3),
    0xE76C: ("chevron_right", 12, 1.2), 0xE76B: ("chevron_left", 12, 1.2),
    0xE70D: ("chevron_down", 12, 1.2), 0xE70E: ("chevron_up", 12, 1.2),
    0xE970: ("chevron_right", 12, 1.0), 0xE96E: ("chevron_down", 12, 1.0),
    0xE721: ("search", 12, 1.0), 0xE710: ("add", 16, 4 / 3), 0xECC8: ("add_circle", 16, 1.0),
    0xE8C6: ("cut", 16, 1.0), 0xE8C8: ("copy", 16, 1.0), 0xE77F: ("clipboard_paste", 16, 1.0),
    0xE8AC: ("rename", 16, 1.0), 0xE72D: ("share", 16, 1.0), 0xE74D: ("delete", 16, 1.0),
    0xE8CB: ("arrow_sort", 16, 1.0), 0xE8FD: ("text_bullet_list", 16, 1.0),
    0xE8DE: ("folder_zip", 16, 1.0), 0xE91B: ("image", 16, 1.0),
    0xE7A7: ("arrow_rotate_counterclockwise", 16, 1.0),
    0xE7A6: ("arrow_rotate_clockwise", 16, 1.0), 0xE777: ("arrow_undo", 16, 1.0),
    0xE712: ("more_horizontal", 16, 1.0),
    0xE90F: ("wrench", 16, 1.0), 0xF167: ("info", 16, 1.0), 0xE8BB: ("dismiss", 16, 1.45),
    0xE921: ("subtract", 16, 1.6), 0xE922: ("maximize", 16, 1.6),
    0xE923: ("square_multiple", 16, 1.6), 0xE841: ("pin", 16, 1.2), 0xE840: ("pin", 16, 1.2),
    0xECA5: ("grid", 16, 1.0), 0xE71C: ("filter", 16, 1.0), 0xE73E: ("checkmark", 16, 4 / 3),
    0xE8F4: ("folder_add", 16, 1.0), 0xE756: ("window_console", 20, 1.25),
    0xE946: ("info", 16, 1.0), 0xE8E5: ("open", 16, 1.0), 0xEC6C: ("tab_add", 20, 1.1),
    0xE89F: ("split_vertical", 16, 1.0), 0xE838: ("folder_open", 16, 1.0),
    0xE7AC: ("apps_list", 20, 1.1), 0xE8EC: ("tag", 16, 1.0), 0xE62F: ("copy_select", 20, 1.1),
    0xE7C3: ("more_horizontal", 16, 1.0), 0xE74C: ("open", 16, 1.0),
    0xE15C: ("content_view", 16, 1.0), 0xE292: ("text_bullet_list_square", 16, 1.0),
    0xE713: ("settings", 20, 1.1), 0xE71B: ("link", 16, 1.0), 0xE71D: ("apps_list", 20, 1.1),
    0xE739: ("square", 16, 1.0), 0xE73F: ("arrow_minimize", 16, 1.0),
    0xE746: ("arrow_sort", 16, 1.0), 0xE793: ("color", 16, 1.0), 0xE7B3: ("eye", 16, 1.0),
    0xE7F4: ("desktop", 20, 1.25), 0xE80F: ("home", 20, 1.25), 0xE823: ("clock", 16, 1.0),
    0xE8A5: ("document", 16, 1.0), 0xE8A7: ("window_new", 16, 1.0),
    0xE8A9: ("split_vertical", 16, 1.0), 0xE8B3: ("text_bullet_list_square", 16, 1.0),
    0xE8C4: ("group_list", 20, 1.1), 0xE8E6: ("square", 16, 1.0),
    0xEC50: ("folder_open", 16, 1.0), 0xF0E2: ("grid", 16, 1.0),
}

# Strokes along the middle of the square run between two pixels; half a pixel (right, down)
# puts them on one.
HALF_PIXEL = {0xE710: (0.5, 0.5), 0xE921: (0, 0.5)}


def window_with_pane(pen, unit):
    """The preview pane's icon: a window with a pane on the right that has room for the
    details pane's three lines (see paint_glyph). No icon of the set has it."""

    def rounded(left, top, right, bottom, radii, clockwise):
        corners = [(left, top), (right, top), (right, bottom), (left, bottom)]
        steps = []
        for i, ((x, y), radius) in enumerate(zip(corners, radii)):
            (px, py), (nx, ny) = corners[i - 1], corners[(i + 1) % 4]
            toward = lambda a, b: (a > b) - (a < b)
            steps.append((
                (x + toward(px, x) * radius, y + toward(py, y) * radius),
                (x, y),
                (x + toward(nx, x) * radius, y + toward(ny, y) * radius),
            ))
        if not clockwise:
            steps = [step[::-1] for step in reversed(steps)]
        at = lambda point: (round(point[0] * unit), round((16 - point[1]) * unit))
        pen.moveTo(at(steps[0][2]))
        for start, corner, end in steps[1:] + steps[:1]:
            pen.lineTo(at(start))
            if start != end:
                pen.qCurveTo(at(corner), at(end))
        pen.closePath()

    rounded(1, 2, 15, 13, (2.5, 2.5, 2.5, 2.5), True)
    rounded(2, 3, 8, 12, (1.5, 0, 0, 1.5), False)
    rounded(9, 3, 14, 12, (0, 1.5, 1.5, 0), False)


def ink(glyph_set, name):
    """What is really drawn. The font's own boxes count an empty outline at the origin, so
    centering by those moves every icon off its button's middle."""
    record = RecordingPen()
    glyph_set[name].draw(record)
    outlines, outline = [], []
    for step in record.value:
        outline.append(step)
        if step[0] in ("closePath", "endPath"):
            outlines.append(outline)
            outline = []
    boxes = []
    for outline in outlines:
        pen = BoundsPen(None)
        for step, points in outline:
            getattr(pen, step)(*points)
        if pen.bounds and pen.bounds[0] < pen.bounds[2] and pen.bounds[1] < pen.bounds[3]:
            boxes.append(pen.bounds)
    return (
        min(box[0] for box in boxes), min(box[1] for box in boxes),
        max(box[2] for box in boxes), max(box[3] for box in boxes),
    )


def main(source, names, out):
    codes = json.load(open(names))
    font = TTFont(source)
    cmap = font.getBestCmap()
    picked = {}
    for code, (icon, size, scale) in GLYPHS.items():
        picked[code] = (cmap[codes[f"ic_fluent_{icon}_{size}_regular"]], size, scale)

    options = subset.Options()
    options.drop_tables += ["GSUB", "GPOS"]
    cutter = subset.Subsetter(options)
    cutter.populate(glyphs=[name for name, _, _ in picked.values()])
    glyph_set = font.getGlyphSet()
    em = font["head"].unitsPerEm
    drawn = {}
    for code, (name, size, scale) in picked.items():
        pen = TTGlyphPen(None)
        left, bottom, right, top = ink(glyph_set, name)
        # Whole units of the design's own grid, so that its lines stay on pixels.
        unit = em / size
        nudge_x, nudge_y = (unit * part for part in HALF_PIXEL.get(code, (0, 0)))
        shift_x = round((em / 2 - (left + right) / 2) / unit) * unit + nudge_x
        shift_y = round((em / 2 - (bottom + top) / 2) / unit) * unit - nudge_y
        around = em / 2 * (1 - scale)
        move = (scale, 0, 0, scale, around + shift_x * scale, around + shift_y * scale)
        glyph_set[name].draw(TransformPen(pen, move))
        drawn[code] = pen.glyph()
    pen = TTGlyphPen(None)
    window_with_pane(pen, em / 16)
    drawn[0xE90D] = pen.glyph()
    cutter.subset(font)

    order = [".notdef"]
    glyphs = {".notdef": TTGlyphPen(None).glyph()}
    metrics = {".notdef": (em, 0)}
    mapping = {}
    for code, glyph in sorted(drawn.items()):
        name = f"uni{code:04X}"
        order.append(name)
        glyph.recalcBounds(None)
        glyphs[name] = glyph
        metrics[name] = (em, getattr(glyph, "xMin", 0))
        mapping[code] = name

    from fontTools.fontBuilder import FontBuilder

    built = FontBuilder(em, isTTF=True)
    built.setupGlyphOrder(order)
    built.setupCharacterMap(mapping)
    built.setupGlyf(glyphs)
    built.setupHorizontalMetrics(metrics)
    built.setupHorizontalHeader(ascent=em, descent=0)
    built.setupNameTable({"familyName": "SExplorer Icons", "styleName": "Regular"})
    built.setupOS2(sTypoAscender=em, sTypoDescender=0, usWinAscent=em, usWinDescent=0)
    built.setupPost()
    built.save(out)


if __name__ == "__main__":
    main(*sys.argv[1:4])
