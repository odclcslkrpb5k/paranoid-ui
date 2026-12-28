# Charts

`Chart` shows what was measured: load, traffic, temperatures, sizes, costs. Lines, or groups of bars. Its documentation has an example, and the gallery another, beside a `Sheet`
that it follows.

- **`Chart::lines(series)`** has a line for each `Series`, whose points have a place along the chart and a value. **`Chart::bars(names, series)`** has a group of bars
  for each name, which stand on zero.
- **What goes on and on:** `span(60.0)` shows the last 60 of a line, and `push` adds what was measured just now. What is out of sight is forgotten, and in any case all but
  the last 100,000 points (`keeps`).
- **The numbers beside it are round,** and as many as have room. `clock` counts in minutes and hours. `unit("%")` stands behind each value, `say_value` and `say_place` write
  them in another way. `range` says from where to where they go, and `from_zero` keeps zero in sight.
- **The pointer tells the values** of all lines at the nearest place, and so do Left, Right, Home and End. `on_mark` and `mark` let two charts show the same place.
- **Ctrl+C copies all of it** as a table with tabs, for a spreadsheet.
- **`limit(90.0, "Limit")`** is a dashed line at a value that matters.
- A value that is no number is a gap in the line.

## Why it looks so

- **Six colours, and no more.** `Theme::series` was searched for by a program (2026-12-28), with the rules of the `dataviz` skill: each stands out on the ground (3:1), and
  any two can be told apart, also by those who see no red or no green. A seventh series is grey. Two charts of six are easier to read than one of twelve.
- **A colour is never all that tells two lines apart:** the names stand above, and the values beside their keys. Texts have the colour of texts.
- **One axis.** Two with different numbers make a reader see a connection that is not there. Take two charts, and `on_mark`.
- Lines are two pixels wide, and the marks behind them faint. Bars have the bevel that all solid things have here.
- **A peak is never lost.** With more points than pixels, each column of pixels shows the lowest and the highest of its points.

Measured on a shared machine (2026-12-28), on 2560x1440: five lines of 100,000 points take 24 ms to draw, of which the ground alone takes 4. One of pure noise as high as the screen takes
0.1 s. In a window of usual size a chart of some hundred points takes less than a millisecond.

`Painter::line` draws the lines, and is there for any view: slanted, with smooth edges, of any width.

**Not there:** pies, anything in three dimensions, two axes, logarithms, bars on top of each other, zooming in with the mouse, and pictures of a chart as files.
