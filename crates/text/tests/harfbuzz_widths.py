"""How wide HarfBuzz makes texts, in units of a font.

Arguments: a font file, then the texts, each of one direction. Prints a number for each."""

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
for text in sys.argv[2:]:
    buffer = P(hb.hb_buffer_create())
    data = text.encode()
    hb.hb_buffer_add_utf8(buffer, data, len(data), 0, len(data))
    hb.hb_buffer_guess_segment_properties(buffer)
    hb.hb_shape(font, buffer, None, 0)
    count = ctypes.c_uint()
    places = hb.hb_buffer_get_glyph_positions(buffer, ctypes.byref(count))
    # Five numbers of four bytes each, of which the first is the advance.
    numbers = ctypes.cast(places, ctypes.POINTER(ctypes.c_int32))
    print(sum(numbers[5 * at] for at in range(count.value)) / units)
