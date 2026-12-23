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
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import TTFont

# code point: (icon, design size, scale)
GLYPHS = {
    0xE72B: ("arrow_left", 16, 1.1), 0xE72A: ("arrow_right", 16, 1.1),
    0xE74A: ("arrow_up", 16, 1.1), 0xE72C: ("arrow_clockwise", 16, 1.1),
    0xE76C: ("chevron_right", 12, 1.25), 0xE76B: ("chevron_left", 12, 1.25),
    0xE70D: ("chevron_down", 12, 1.25), 0xE70E: ("chevron_up", 12, 1.25),
    0xE970: ("chevron_right", 12, 1.0), 0xE96E: ("chevron_down", 12, 1.0),
    0xE721: ("search", 16, 1.1), 0xE710: ("add", 16, 1.2), 0xECC8: ("add_circle", 20, 1.1),
    0xE8C6: ("cut", 20, 1.1), 0xE8C8: ("copy", 20, 1.1), 0xE77F: ("clipboard_paste", 20, 1.1),
    0xE8AC: ("rename", 20, 1.1), 0xE72D: ("share", 20, 1.1), 0xE74D: ("delete", 20, 1.1),
    0xE8CB: ("arrow_sort", 20, 1.1), 0xE8FD: ("text_bullet_list", 20, 1.1),
    0xE8DE: ("folder_zip", 20, 1.1), 0xE91B: ("image", 20, 1.1),
    0xE7A7: ("arrow_rotate_counterclockwise", 20, 1.1),
    0xE7A6: ("arrow_rotate_clockwise", 20, 1.1), 0xE777: ("arrow_undo", 20, 1.1),
    0xE712: ("more_horizontal", 20, 1.1), 0xE90D: ("layout_column_two", 20, 1.1),
    0xE90F: ("wrench", 20, 1.1), 0xF167: ("info", 20, 1.1), 0xE8BB: ("dismiss", 12, 1.2),
    0xE921: ("subtract", 12, 1.2), 0xE922: ("maximize", 16, 1.2),
    0xE923: ("square_multiple", 16, 1.1), 0xE841: ("pin", 16, 1.1), 0xE840: ("pin", 16, 1.1),
    0xECA5: ("grid", 20, 1.1), 0xE71C: ("filter", 20, 1.1), 0xE73E: ("checkmark", 16, 1.0),
    0xE8F4: ("folder_add", 20, 1.1), 0xE756: ("window_console", 20, 1.1),
    0xE946: ("info", 20, 1.1), 0xE8E5: ("open", 20, 1.1), 0xEC6C: ("tab_add", 20, 1.1),
    0xE89F: ("split_vertical", 20, 1.1), 0xE838: ("folder_open", 20, 1.1),
    0xE7AC: ("apps_list", 20, 1.1), 0xE8EC: ("tag", 20, 1.1), 0xE62F: ("copy_select", 20, 1.1),
    0xE7C3: ("more_horizontal", 20, 1.1), 0xE74C: ("open", 20, 1.1),
    0xE15C: ("content_view", 20, 1.1), 0xE292: ("text_bullet_list_square", 20, 1.1),
    0xE713: ("settings", 20, 1.1), 0xE71B: ("link", 20, 1.1), 0xE71D: ("apps_list", 20, 1.1),
    0xE739: ("square", 20, 1.1), 0xE73F: ("arrow_minimize", 20, 1.1),
    0xE746: ("arrow_sort", 20, 1.1), 0xE793: ("color", 20, 1.1), 0xE7B3: ("eye", 20, 1.1),
    0xE7F4: ("desktop", 20, 1.1), 0xE80F: ("home", 20, 1.1), 0xE823: ("clock", 20, 1.1),
    0xE8A5: ("document", 20, 1.1), 0xE8A7: ("window_new", 20, 1.1),
    0xE8A9: ("split_vertical", 20, 1.1), 0xE8B3: ("text_bullet_list_square", 20, 1.1),
    0xE8C4: ("group_list", 20, 1.1), 0xE8E6: ("square", 20, 1.1),
    0xEC50: ("folder_open", 20, 1.1), 0xF0E2: ("grid", 20, 1.1),
}


def main(source, names, out):
    codes = json.load(open(names))
    font = TTFont(source)
    cmap = font.getBestCmap()
    picked = {}
    for code, (icon, size, scale) in GLYPHS.items():
        picked[code] = (cmap[codes[f"ic_fluent_{icon}_{size}_regular"]], scale)

    options = subset.Options()
    options.drop_tables += ["GSUB", "GPOS"]
    cutter = subset.Subsetter(options)
    cutter.populate(glyphs=[name for name, _ in picked.values()])
    glyph_set = font.getGlyphSet()
    em = font["head"].unitsPerEm
    drawn = {}
    for code, (name, scale) in picked.items():
        pen = TTGlyphPen(None)
        glyph = font["glyf"][name]
        middle_x = (glyph.xMin + glyph.xMax) / 2
        middle_y = (glyph.yMin + glyph.yMax) / 2
        move = (scale, 0, 0, scale, em / 2 - middle_x * scale, em / 2 - middle_y * scale)
        glyph_set[name].draw(TransformPen(pen, move))
        drawn[code] = pen.glyph()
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
