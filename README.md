# paranoid-ui

A small GUI toolkit for Linux (X11) in Rust, with no `unsafe` code of its own. Hard bevels, right
angles, no flat design: that is `CLASSIC`, the default and so far only official theme. An
application can bring its own.

![The gallery: every widget there is](docs/gallery.png)

In priority order, it aims to be:

1. **Bulletproof.** `unsafe` is forbidden in every crate. Widgets are reached through handles that
   cannot dangle, and no application code runs inside the toolkit's.
2. **Fast.** Only what changed is drawn, into memory shared with the X server.
3. **Accurate.** Text widths match FreeType's, and what is drawn piece by piece is tested to equal
   what is drawn whole.

**Status: milestone 1.** Labels, buttons, toggles, one-line entries and panels, in one window. It
has no clipboard, scrolling, lists or menus yet, so it cannot replace GTK in an application today.
[The plan](docs/plan.md) lists what comes next and every known gap, and the [wish list](docs/wishlist.md) what may come some day.

- [How to use it](crates/ui/README.md)
- [Dependencies, and the `unsafe` they bring](docs/dependencies.md)

## Development

Only Docker is needed.

```sh
docker compose run --build --rm check   # the gate
docker compose run --rm prove-checks    # plants a bug for each check
```

## License

MIT. `fixtures/fonts` holds Liberation Sans, for tests only, under the SIL Open Font License.
