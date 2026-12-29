# The application-drawn view

A widget whose content the application keeps and draws: a file view, a document. The toolkit gives it
events and a place to paint, and draws the scrollbar beside it. The code is
`crates/ui/src/view.rs`; its tests are `crates/ui/tests/view.rs`. Quoin's session reviewed the shape
on 2026-12-22, and most of what follows is there because of that review.

```rust,ignore
pub trait View<M>: Any {
    fn layout(&mut self, cx: &Context<'_>, text: &mut Measure<'_>) -> Response<M>;
    fn scroll(&self) -> Scroll;
    fn event(&mut self, cx: &Context<'_>, event: ViewEvent) -> Response<M>;
    fn paint(&self, cx: &Context<'_>, painter: &mut Painter<'_>);
}
```

## Responses

`layout`, `event` and `update_view` all answer with a `Response`, in the same words: messages, a part
to draw again, everything to draw again, a new layout, timers, a bell.

- **Several messages** may be given, and keep their order. The application's `update` has handled
  all of them before the next event is given to anyone.
- **`ui.update_view(id, |view| ...)`** does only what its response says. An icon that arrived is
  `Response::none().redraw_only(cell)`: nothing is measured or laid out.
- **`menu(part, menu)`** opens a menu by a part of the view, without a message to ask for it.
- **`unused()`** passes a key on to the application's `on_key`.
- **`map(translate)`** gives the same with other messages. A view that is to run in several programs, such as in a window and in a
  [forme](forme.md), has messages of its own inside, and is a `View<M>` for every `M: From<Own>`: `self.own_event(cx, event).map(M::from)`.

## The path bar

`PathBar` is such a view, ready made: the way to a place as a row of buttons, as in Quoin and in the file dialogs. The
values behind the buttons are the application's own, and labels are shown as they are given. Its documentation
has an example.

## The shuttle

`Shuttle` is one too: a place between 0 and an end, in whole numbers of what the application counts in, to be dragged.
It is made for films (owner, 2026-12-26).

- **Taking it, dragging it and letting it go** are messages of their own. Taken by hand it does not move until the hand
  does, and `set_position` does not take it out of the hand.
- **Only what it moves over is drawn again.**
- **For a volume:** `Shuttle::new(100).wheel(5)` goes up by 5 with a notch of the wheel. `set_position` sends no message, and the room
  that `add_view` is told is the least it gets. `ui.limit_width(volume, 150)` keeps it short in a wide window.
- **`film_strip(size)`** paints what it moves over with stills. The strip works out how many it has room for and asks for
  those, by the places they show: `on_stills`. They may come one by one, in any order and late. Until one is
  there, one from close by stands in, if there is any, and never one from further away.

## The tree

`Tree` has rows that open to show more rows: folders, an outline, the parts of a message. `Tree::new()` has one column and no heading,
for the pane at the side of a window. `Tree::with_columns` has several, and is a `Table` in all else: headings that sort, widths,
`several`, scrolling to the side. The gallery has an example.

- **Rows are named by keys** of the application's own, everywhere. No two in the tree may have the same: the second is left out.
- **What is below a row** is set with `set_below(Some(key), rows)`, and the outermost with `None`. Rows are not given with others in them,
  so an outline from a stranger that goes 200,000 levels deep is only slow to read, and ends nothing.
- **Fetched when it is opened:** a row that is a `branch()`, and of which nobody has said what is below it, sends the message of
  `on_want`. Until the answer comes there is a row that says "Loading ...". `refuse(key, "No network")` says why there is none, and the user can
  try again. An answer for a row that is gone meanwhile does nothing.
- **To read a folder once more,** call `set_below` again with all of it. What was there before stays open and selected.
- **It sorts** the rows below each row, and never takes one away from where it belongs.
- **Nothing that is hidden is selected.** When a branch is closed around the selected row, the branch is selected instead, and with
  `several` all others in it are no longer. If the user closed it, `on_select` tells.
- **`select(key)`** opens all that a row is below, and brings it in sight.
- **The keyboard:** Right opens a row, or goes to the first below it. Left closes it, or goes to the one above. `+` and `-` open and close
  too. Enter and a double click do what `on_activate` says, or else open and close.
- **Speed:** a branch with 100,000 rows opens in 14 ms, and in 39 ms if they have to be sorted (measured on 2026-12-27).
- **Not there:** lines between the signs, dragging rows to another place, and typing the start of a name to go there.

## Drop-down lists

`Dropdown` lets the user choose one of many in the room of a button. It is a view: `ui.add_view(parent, dropdown, Size::new(220, 0))`.
A `Choice` has a key of the application's own, a text, and perhaps a picture and a short detail. `on_change` gives the keys.

| Kind | How |
| --- | --- |
| One of a fixed list | `Dropdown::new(choices)`. Typing goes to what begins so |
| To search in | `.searchable()`: a field above the list. Every word typed must be in the text; what begins so comes first |
| Fetched when wanted | `.on_want(message)`, with any of the others |
| Several | `.several()`: each chosen one is a chip with a cross, and the list stays open |
| Any other text as well | `Entry::new().choices(choices)`: an entry that suggests |

- **Fetching:** the message has a `ChoiceQuery` with the text that was typed and how many are there already (`from`). Answer with
  `supply(&query, choices, has_more)`, or say what went wrong with `refuse(&query, "No network")`, after which the user can try
  again. An entry is answered through `ui.supply_choices` and `ui.refuse_choices`. An answer that comes after something else was typed
  is dropped, so the application need not keep them in order. Letters typed quickly are one question. The next ones are
  asked for before the user comes to the end. **Do the search yourself:** what is supplied is shown as it comes.
- **As wide as its text:** `.fitting(200)` gives it the width of its widest choice in whatever font the user has, and never more than that. A film's or
  a device's names come from strangers, and one of 500 letters must not push the rest out of the window.
- **What was chosen** need not be among the choices that are here: `chosen` and `set_chosen` take whole `Choice`s, for a setting
  that was kept when the list was not yet fetched.
- **Chips** take up to 3 lines (`lines`), and then "and 12 more" stands at the end, which names them when the pointer rests on it.
  The control grows once the list is closed, so that the list never lies over it. Backspace marks the last chip, and takes it
  away at the second press; Left and Right go to the others.
- **The wheel changes nothing** over a closed one. Too many settings were changed that way by scrolling a page.
- **A secret entry has no choices,** even if it is given some: what is typed there is never sent off to be searched for.
- **Not there:** headings between choices, choices that cannot be chosen, and a menu of the right button in the search field, where
  Ctrl+C, Ctrl+X and Ctrl+V work.

## The table

For cells to select and to type in, there is `Sheet`: [sheet.md](sheet.md).

`Table` is a ready one for rows and columns to read. It holds data of the application's own, for which that says how many
rows there are and what is in a cell (`TableData`), and it asks for the cells in sight and no others: a million rows cost what a
screenful does. Its documentation has an example, and the gallery another.

- **Change the data** with `table.change(|data| ...)`. With `key` and `find` what is selected stays so when rows come, go or
  are sorted, and a click counts for the row that the user saw: a table that changes every second is safe to click in.
- **It sorts by itself.** A click on the heading of a column that `sorts` sorts by what its cells show, and the next click the
  other way round. Texts are sorted as people do: "file 9" before "File 10". `TableData::sort_key` gives a number or a date
  where the text will not do: "1.10", "-5", "896 MiB" beside "2 GiB". Rows without anything come last. The data stays as it is, and
  all row numbers are the data's.
- **Or the application sorts,** what it does not have all of: with `on_sort`, which says the column. It then shows that with `sort_by`.
- **Pages:** `pages_of(100)` shows so many rows at a time, and a `Pager` has the buttons and the number for it. Page Down on the last row
  goes on to the next page. Ctrl+A selects what is on the page, and what was selected on others stays so: `chosen` has all.
  A table needs none to be fast. They are for what people count in pages, and for what comes from elsewhere in pages: `Pager`
  works without a `Table` too, for that.
- **Columns** are dragged wider at their right border, made to fit there by a double click, and moved by their headings.
  `on_turn_column` gives the headings a menu to hide some. `arrangement` is all of that to be kept, and `arrange` has it back.
- **A column without a width** gets one from its title and the rows in sight, once. One that `grows` takes the room left over.
- **Data that takes time** may give empty cells first: `on_sight` says which rows are wanted, and `change` brings them.
- **All rows are as high,** in one line. A text that has no room is cut at its end, and shown whole when the pointer rests on it.
- **A menu for the rows:** `on_menu(|row, part| ...)`, by the right button or the Menu key. Answer with `ui.open_menu_by(table, Some(part),
  menu)`. A press on a row that is not selected selects it first; on one of several it leaves them, and the menu is about all that
  `chosen` says. `List` and `Tree` have the same.
- **The keyboard** has what it has in a `List`, and Left and Right scroll to the side. Up on the first row goes to the headings:
  there Enter sorts, the arrows go to the others, with Shift they change the width and with Ctrl move the column, and the Menu key
  opens the menu of columns. Down goes back.

Measured with `bench` (2026-12-27, a shared machine): a screen of 2560x1440 with some 1,700 cells, all of them others at each step, takes
6 ms to draw. Sorting a million rows by their texts takes 0.7 s, in which the window does nothing else.

## Layout and scrolling

- **`layout` is called** when the room, the fonts or the theme changed, or a response asked for it. All
  of the view is drawn afterwards. It may send messages: which items came into sight, or that the
  selection lost one.
- **Up to three times in a row:** first with all the room. If `scroll` then says that there is more than a
  page, the bar is shown and `layout` is called again with the room beside it. The bar then stays,
  even if everything fits now. With two bars, the room that one takes may make the other needed. Messages of all calls are
  delivered.
- **Do not write down a new scroll position in `layout`.** The first call may see more room than there
  will be. Keep what the position means (an item, and how far into it), work out the number in
  `scroll`, and change it only in `event`.
- **`height`** may say the least height, if that follows from the fonts, for a view that is a single line.
- **Widths may be kept** as long as `text.generation()` stays the same.
- **The view owns the position.** The scrollbar is a picture of `scroll()`, and moving it sends
  `ScrollTo`. Its lengths are `i64`. The axis may change while running, and the bar moves with it.
- **In both directions:** `scroll_aside` describes a second scrollbar, across the first. It moves with `ScrollAsideTo`, and with
  `WheelAside`: a wheel to the side, two fingers, or the usual wheel with Shift. All three are told so only while that bar is there.
- **Otherwise the wheel has no direction:** either wheel gives 120ths of a step, positive for further on.
  Of two fingers on a touchpad, the way they mostly go counts, and what they drift aside is dropped.

## Text of mixed styles

```rust,ignore
let rich = RichText::new(text, face, ink).mark(4..9, Mark::Bold).mark(20..26, Mark::Underline);
let layout = measure.lay_out(&rich, Some(width));   // in `layout`: keep it
painter.layout(at, &layout);                        // in `paint`
let byte = layout.index_at(point);                  // in `event`, and it needs no fonts
```

- **Marks may overlap.** The last given wins, but `Scale` multiplies. `face` names a family: the
  interface's own, a sans-serif or one with letters of one width. `typefaces().size()` is the size the
  desktop has set.
- **Lines break where Unicode says they may** (UAX 14), and within a word only if no line has room for it.
- **`Room` keeps a place** for a picture. `layout.rooms()` says where they are; the view draws them.
- **A `Layout` is plain data.** A thread can make it: give it `measure.typefaces()` and it makes a
  `Typesetter` of its own. Lay out again when `generation()` changed, and to change a colour.
- **A colour has no opacity:** mix it with what is behind it first (`Color::over`).
- **Fonts are found when first needed,** which takes some 40 ms for the two families together.
  `Typefaces::load` does it early, on any thread.
- **To select text,** keep two places as part and byte, and nothing else. `layout.nearest(point)` is the
  place for a press or a drag, wherever the pointer is; `index_at` is for links, and has nothing to say
  beside the text. `layout.rects(bytes)` is what to fill behind the text, and `word_at` what a double
  click selects. No layout is made again: `rects` takes some 6 microseconds in a text of 2 MB.
- **While the pointer is held outside the view,** scroll at a timer (`Response::timer`) and look at
  `cx.pointer`. `ui.offer_selected_text` gives the text to the middle button at the end, in pieces if it
  is large. `View::pointer` says what the mouse looks like.
- `crates/gallery/src/text.rs` does all of this.
- **The width of a text is not the sum of the widths of its parts:** pairs of letters are kerned, and Arabic ones join. Where a byte of a
  line is, `Measure::width_to` says. What is in which script, and what is not there: [text.md](text.md).
- **Emoji are in colour,** in all text here: from the font that fontconfig names for `emoji`, if that
  holds PNG pictures (`CBDT`), as Ubuntu's Noto Color Emoji does. Flags, skins and professions of several
  characters are one picture, and one step for the caret. A sign that is text by itself, like a heart,
  is a picture if U+FE0F follows it, or if no other font has it. The first emoji of a program takes some
  10 ms.

Measured with `bench` (2026-12-22): 1 MB in 4,000 paragraphs of mixed styles takes 25 ms. Pango took 750
for the same text and came to the same height; it also shapes the text, which we do not.

One paragraph of 2 MB takes 75 ms. Texts made to be slow, with a hundred thousand emoji joined to one,
take no longer than others: they once took seconds.

## Pictures from files

```rust,ignore
let file = ImageFile::new(&bytes)?;                 // what it is and how large: microseconds
let room = file.size_in(Size::new(width, i32::MAX)); // the size it will have: lay out with this
let read = file.read(room, &fonts)?;                // on a thread
painter.image(at, &read.image);
```

- **PNG, JPEG, GIF, WebP and SVG,** all by paranoid-codecs. The first bytes say which it is, and not the name. Of an
  animation it is the first image. No AVIF or HEIF.
- **Read on a thread.** A photograph of 12 million pixels takes some 60 ms, a badge 5, and a hostile file up
  to some seconds: work and memory are bounded. `Image` can be sent between threads.
- **`read` makes a picture as large as the room lets it be.** Photographs are unpacked no larger than that needs
  and turned upright. Only a drawing is made larger than it is; read it again when its size changes.
- **`fonts`** is `measure.typefaces().for_drawings()`: keep one for all pictures. A drawing gets the
  sans-serif or the font with letters of one width, bold and italic, whatever name it asks for.
- **`is_whole`** is false if the file is damaged, or a drawing needs something unknown. Nothing outside a file
  is ever read: not what an SVG refers to, by path or by address.
- **For icons of your own** `from_png` is enough, and refuses what is larger than 2048 pixels.

## Pointer

- **Points are the view's own,** from its top left corner, whatever its scroll position. They fall
  outside it while a button is held.
- **Several buttons may be down.** From the first press in the view until the last release, every
  press, move and release goes to it. `Moved` arrives only while a button is down. A press made
  elsewhere never shows here, not even its release.
- **A press gives the view the keyboard first:** `Focus(true)` comes before `Pressed`.
- **Clicks count on:** 1, 2, 3, 4, while each press is within 400 ms and 5 pixels of the last, with the
  same button. Act on exactly 2 for a double click.
- **Back and forward buttons** never reach the view. They go to `ui.on_button`, wherever they fall.
- **`Cancelled` ends all presses at once,** and no release follows: the window lost the keyboard, the
  view was disabled or hidden, a menu opened, or a drag began.
- **A menu** is opened by the application, in answer to a message: `ui.open_menu` at the pointer, or
  `ui.open_menu_by(id, Some(rect), menu)` by an item, whose rectangle is the view's own.
- **A new layout while a button is down** makes up no movement. `cx.pointer` says where the pointer
  is. Keep what was pressed as an item, not a place.
- **Hovering** is for views whose `hovers` says so. `Hover(Some(point))` comes when the pointer moves with no
  button down, and again when a scroll, a layout or a release may have put something else under it. After
  `Hover(None)` it is elsewhere. While a button is down there is none, and while a menu is open neither: what
  the menu is about stays lit. Answer with a redraw of what changed, and with nothing if nothing did.
- **`tip_measured`** is `tip` for a view that has to measure for it, such as whether a text is cut.
- **`tip(point)`** gives a line of text about a part of the view, and that part: where a link leads. It is shown
  below the part once the pointer rests there. It needs no `hovers`.
- **`cx.drag_threshold`** is how far the pointer moves before a press is a drag. `Response::drag`
  starts one; `drag_over` and `dropped` take one. [drag.md](drag.md) has all of it.

## Painting

- **Paint takes `&self`.** Every call is clipped to `painter.exposed()`, so painting too much is slow
  but never wrong. The tests paint both ways and compare.
- **The focus look is the view's own.** Draw it when `cx.focus_visible`: the view has the keyboard, and
  the keyboard was used last and not the mouse.

## Time

Timers have a tag; setting one again replaces it. `run` keeps the clock. A test moves it with
`ui.advance(duration)`.

## Not here, on purpose

- **The output's scale.** `Context` can gain a field without breaking anyone. One that is always 1
  would only be code nobody has ever run.
- **A way to measure on another thread.** 100,000 names take about 8 ms (2026-12-22, a shared machine:
  `cargo run --release -p paranoid-ui-gallery --bin bench`), and some 25 ms more the first time, to
  open fonts.
