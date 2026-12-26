# Dependencies

Each is here because writing it ourselves would be worse. `unsafe_code = "forbid"` covers our own
crates; the last column says what each dependency brings of its own. Counted by searching the source
of the pinned version for the word; no dependency has been audited line by line.

| Crate | Why | `unsafe` |
| --- | --- | --- |
| `skrifa`, `read-fonts` | Outlines, TrueType hinting, metrics | Forbidden in both |
| `font-types` | Comes with `read-fonts` | 4 lines: big-endian numbers over bytes |
| `bytemuck`, `bytemuck_derive` | Comes with `read-fonts` | Yes, 323 and 7 lines: that is its purpose |
| `yoke`, `stable_deref_trait`, `smallvec`, `once_cell`, `foldhash` | Come with `read-fonts` | Yes: 90, 28, 83, 47 and 10 lines |
| `zerofrom` | Comes with `yoke` | None found |
| `bitflags`, `gethostname` | Come with `rustix` and `x11rb` | 2 lines each |
| `paranoid-png`, `-jpeg`, `-gif`, `-svg`, and what they need: `-inflate`, `-lzw`, `-pixels`, `-xml`, `-vector`, `-font`, `-unicode`, `-webp` | Image files, by the owner's rule; `-xml` also reads the desktop's list of recent files | Forbidden in all |
| `paranoid-dbus` | The desktop's services, by the owner's own client: drives in the file dialog | Forbidden |
| `unicode-segmentation` | Where a caret may stand | Denied |
| `unicode-linebreak` | Where a line may break (UAX 14, Unicode 15) | None found |
| `x11rb` | The X protocol without Xlib | Forbidden, as its `allow-unsafe-code` is off |
| `x11rb-protocol` | Comes with `x11rb` | None found |
| `rustix`, `linux-raw-sys` | `memfd`, seals, `poll`, sockets, the clock | Yes: system calls, no libc wrapper |

Not used, and why:

- **`harfrust`** (shaping) forbids `unsafe` itself, but is another large parser. Text
  here is one glyph per character until an application needs more.
- **`fontconfig`** is C. `fc-match` runs as its own process instead.
- **`tiny-skia`**, **`swash`**, **`fontdue`** have `unsafe` in their pixel loops. The rasteriser
  here is about 200 lines.
- **`libxkbcommon`** is C. The server's core keyboard map does for ordinary layouts.
