"""What HarfBuzz makes of pairs of letters: the kerning alone, in pixels at 256 an em.

Arguments: a font file, then the characters. Prints the room between each pair, a line for each first one."""

import ctypes
import sys

hb = ctypes.CDLL("libharfbuzz.so.0")
for name in ("blob_create_from_file", "face_create", "font_create", "buffer_create", "buffer_get_glyph_positions"):
    getattr(hb, "hb_" + name).restype = ctypes.c_void_p
P = ctypes.c_void_p

face = P(hb.hb_face_create(P(hb.hb_blob_create_from_file(sys.argv[1].encode())), 0))
units = hb.hb_face_get_upem(face)
font = P(hb.hb_font_create(face))
hb.hb_font_set_scale(font, units, units)
buffer = P(hb.hb_buffer_create())


class Feature(ctypes.Structure):
    _fields_ = [("tag", ctypes.c_uint32), ("value", ctypes.c_uint32), ("start", ctypes.c_uint), ("end", ctypes.c_uint)]


# Of all that a font can do to letters, only the kerning.
OFF = ["liga", "clig", "calt", "rlig", "ccmp", "locl", "dist"]
features = (Feature * len(OFF))(*[Feature(int.from_bytes(tag.encode(), "big"), 0, 0, 0xFFFFFFFF) for tag in OFF])


def width(text):
    hb.hb_buffer_reset(buffer)
    data = text.encode()
    hb.hb_buffer_add_utf8(buffer, data, len(data), 0, len(data))
    hb.hb_buffer_guess_segment_properties(buffer)
    hb.hb_shape(font, buffer, features, len(OFF))
    count = ctypes.c_uint()
    places = hb.hb_buffer_get_glyph_positions(buffer, ctypes.byref(count))
    # Five numbers of four bytes each, of which the first is the advance.
    numbers = ctypes.cast(places, ctypes.POINTER(ctypes.c_int32))
    return sum(numbers[5 * at] for at in range(count.value))


letters = sys.argv[2]
alone = {c: width(c) for c in letters}
for first in letters:
    row = [(width(first + second) - alone[first] - alone[second]) * 256 / units for second in letters]
    print(" ".join(f"{room:.3f}" for room in row))
