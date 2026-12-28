# Wish list

Components that no application needs now, and that would make others possible (owner, 2026-12-27). Nothing here is
begun, promised or in an order. What an application needs goes into [the plan](plan.md) instead, and whatever is begun moves
there. An entry says what it is for, what it is made of, what is missing first, and what it is not.

## Charts

Lines and bars, for what is measured: load, traffic, temperatures, sizes.

- **Made of:** a view with axes, round numbers at them, and one or several series. A line that grows at the right as time passes, where
  only what is new is drawn. What is under the pointer is told in numbers.
- **How:** the data is thinned to the pixels there are, keeping the highest and the lowest: a peak must not be lost.
- **Missing first:** slanted lines with smooth edges. A `Painter` fills rectangles and draws pictures and text.
- **What it is not:** a library for statistics. No pies, nothing in three dimensions.
