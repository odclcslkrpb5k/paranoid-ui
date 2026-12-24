# Reviews of the standard's tools

Nothing is adopted blindly (AD-7): read a tool before its commit is pinned in the Dockerfile, and
the whole change before the pin moves. One section per commit, newest first, each with three
fields: `From:` (the commit before it, or none), `Ran:` and `Found:`. A flaw is reported to the
standard and corrected there; the pin waits.

## 465162c272e82bea3792550a0972091193eecafc

From: 67314da9e0b0e8b22ce9fbacf269c9d4b45b3ca4
Ran: read the whole change under `tools/rust/*/src` and `support`, and the README files; installed them with
`cargo install --locked`; ran each on this tree.
Found: no network use and no `unsafe`; what they write is where it was. `prove-checks` runs the commands that
`tools/plants.txt` names, without a shell and in its copy. `panic-sites` names the function that a panic is written
in, whatever was inlined, so its list is another: read again in docs/panics.md.

## 67314da9e0b0e8b22ce9fbacf269c9d4b45b3ca4

From: none
Ran: read `support`, `panic-sites`, `prove-checks` and most of `rust-checks` (the second half of
`constants.rs` was not read); installed them with `cargo install --locked`; ran each on this tree.
Found: no network use and no `unsafe`. `panic-sites` and `prove-checks` write and delete only under
`.cache`, apart from the two record files they are asked to write; `prove-checks` clears git's
location variables, so its copy cannot touch the real index.
