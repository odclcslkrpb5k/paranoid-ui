# Dependencies

Each is here because writing it ourselves would be worse. `unsafe_code = "forbid"` covers our own
crates; the last column says what each dependency brings of its own. Counted by searching the source
of the pinned version for the word; no dependency has been audited line by line.

| Crate | Why | `unsafe` |
| --- | --- | --- |
| `paranoid-font`, `paranoid-unicode` | Fonts: outlines, which character is which glyph, kerning, and shaping. The owner's own (2026-12-27); it does not run a font's hints | Forbidden in both |
| `bitflags`, `gethostname` | Come with `rustix` and `x11rb` | 2 lines each |
| `paranoid-png`, `-jpeg`, `-gif`, `-svg`, and what they need: `-inflate`, `-lzw`, `-pixels`, `-xml`, `-vector`, `-webp` | Image files, by the owner's rule; `-xml` also reads the desktop's list of recent files | Forbidden in all |
| `paranoid-dbus` | The desktop's services, by the owner's own client: drives in the file dialog | Forbidden |
| `paranoid-sandbox` | The lock for a program that shows strangers' files in another's window, by the owner's own crate. Only in programs that are formes or show them: `crates/forme-program` and `crates/chase` | Yes: system calls and a heap, in three places, each with its reason |
| `unicode-segmentation` | Where a caret may stand | Denied |
| `unicode-linebreak` | Where a line may break (UAX 14, Unicode 15) | None found |
| `x11rb` | The X protocol without Xlib | Forbidden, as its `allow-unsafe-code` is off |
| `x11rb-protocol` | Comes with `x11rb` | None found |
| `rustix`, `linux-raw-sys` | `memfd`, seals, `poll`, sockets, the clock; for documents: swapping files, locks, attributes, `inotify` | Yes: system calls, no libc wrapper |

Not used, and why:

- **`libfuzzer-sys`** and `cargo-fuzz` are for the fuzz target alone (`fuzz/`, with a lockfile of its own), and in no program. The first has
  `unsafe` and C++: it is LLVM's fuzzer.
- **`skrifa`** read fonts here until 2026-12-27. It is good, and forbids `unsafe`, but brought 17 more crates, several of which have some, and
  has places for a panic. What it did more was hinting: letters are a little softer without (owner, who compared both).
- **`harfrust`** (shaping) is another large parser, and `paranoid-font` has all of it.
- **`fontconfig`** is C. `fc-match` runs as its own process instead.
- **`tiny-skia`**, **`swash`**, **`fontdue`** have `unsafe` in their pixel loops. The rasteriser
  here is about 200 lines.
- **`libxkbcommon`** is C. The server's core keyboard map does for ordinary layouts.
