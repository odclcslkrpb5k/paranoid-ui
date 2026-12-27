# Text in all scripts

For whoever shows text that may be in any language: names of files, titles, subtitles, documents. There is nothing to turn on.
`Label`, lists, tables, menus, `Entry`, `RichText` and `Painter` all go through the same code.

- **Arabic letters join,** Hebrew and Arabic go from right to left, the signs of Hindi, Thai, Khmer and others stand where they belong,
  and an accent stands on its letter, also in names from macOS, which writes `e` and the accent apart. Numbers and Latin words among
  them go from left to right (Unicode's UAX 9).
- **A line of its own** (a label, a cell, a name) takes its direction from its first letter, and begins on the left of its room all the
  same, as in GTK.
- **A paragraph** (`RichText`) that begins in Hebrew or Arabic begins on the right: `Align::Start`, which is what it does if nothing is
  said. `Align::Left` is always left.
- **What is selected** may be in several places of one line, since what is together in the text need not be on the screen.
  `Layout::rects` gives several rectangles for it. A selection is always one range of bytes.

## Names that lie

Unicode has invisible characters that turn the direction of a text. A file `photo[U+202E]gpj.exe` would look like `photoexe.jpg`. In a line of its
own **they do nothing here**, and are not shown either. In a paragraph those that a writer of Hebrew needs work, and those that turn the letters
of a word around do not. A name with real Hebrew or Arabic letters in it is still shown in the order of those scripts, as everywhere:
its ending may stand on the left. A program for which that matters says elsewhere what kind of file it is.

## What it costs

Text without such letters, which is nearly all, never comes to that code: widths, lists and tables take as long as before. A document takes
8% longer to lay out, 19 ms for 1 MB (`bench`, 2026-12-27), since it is asked whether it goes both ways. Lines that were set are kept, up to 64 KiB
of their text.

## How it was checked

- Words in Arabic, with and without vowels, in Hebrew with points and in Hindi are as wide as HarfBuzz makes them, in the tests.
- Lines in ten scripts looked the same as GTK's beside them (2026-12-27).
- Any mixture of scripts, marks and invisible characters: the letters of a line are as wide as the line, what is made to fit fits, and a point
  finds the letter that is there (100,000 texts each, and some in each run of the tests). The fuzzer asks the same of damaged fonts.

## Not there

- **The arrow keys of an `Entry`** go through the text and not over the screen: in Hebrew, Left goes to the right. That comes with the
  editor ([plan.md](plan.md)).
- **All lines are as high as the interface's font wants.** Tall letters, as in Burmese, lose a pixel or two at the top.
- **Forms by language:** a font's own forms for Serbian or Turkish, or for Chinese as against Japanese, are not asked for.
- **Lines of Thai, Lao and Khmer** break at spaces only: their words are not told apart.
- **A word in two styles** does not join where the style changes.
- **Ligatures** in Latin, Greek and Cyrillic, such as `fi`, are not made.
- Text from top to bottom.
