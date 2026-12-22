# paranoid-ui

A GUI toolkit for X11 in safe Rust. Priorities in order: security, speed, accuracy. It follows the
[Paranoid standard](https://github.com/odclcslkrpb5k/paranoid-typescript) and its Rust appendix.

- **Using the toolkit** from another project: read `crates/ui/README.md`. Its example is compiled
  by the gate.
- `docs/view.md` and `docs/windows.md` say what applications may count on. A change to that is a change
  for Quoin: tell its session what breaks.
- **Working on it:** `docs/plan.md` has the decisions, the milestones and the known gaps. Update it
  in the same commit as what changes it.

## Rules

- `unsafe` is forbidden in every crate. Do not propose an exception; find the design without it.
- The gate is `docker compose run --build --rm check`. The pre-push hook wants its pass. Planted
  bugs: `docker compose run --rm prove-checks`. A new check or behaviour worth protecting gets a
  plant.
- An image file is read by the codec for its format in
  [paranoid-codecs](https://github.com/odclcslkrpb5k/paranoid-codecs), SVG included. If there is
  none, build it there first; never take another decoder meanwhile. `deny.toml` refuses the usual
  ones.
- X11 is the target, Wayland a distant one. No public type or method may need what Wayland lacks:
  `docs/plan.md` lists it. Only `crates/x11` names X11 types.
- A new dependency needs a row in `docs/dependencies.md`, with its `unsafe` counted.
- All arithmetic on pixels saturates. All drawing goes through `Canvas::each_row`, which clips.
- Every colour and measure a theme could want to change is a field of `Theme`, never a number in a
  widget. `CLASSIC` is the only official theme.
- Test a widget through `Ui` (`crates/ui/tests/ui.rs`), as events and pixels. Only what needs a real
  server goes in `crates/gallery/tests/window.rs`.
- Look at what you draw: run the gallery under Xvfb and open a screenshot.
- Do not add files from any existing GTK theme: they derive from GPL work.
