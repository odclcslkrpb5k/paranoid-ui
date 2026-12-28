# Reviews of the standard's tools

Nothing is adopted blindly (AD-7): read a tool before its commit is pinned in the Dockerfile, and
the whole change before the pin moves. One section per commit, newest first, each with three
fields: `From:` (the commit before it, or none), `Ran:` and `Found:`. A flaw is reported to the
standard and corrected there; the pin waits.

## a728383f56cc88fcdf2ea8ecab0b9dab1fb5ba5f

From: 87f6dffe3ce3f27367352ee895471eed66fe138a
Ran: read the change under `tools/rust/*/src`, 20 lines in `panic-sites`; installed them with `cargo install --locked`; took the numbers off
our record as the README says, and compared it with a list made anew.
Found: a number that LLVM adds to a mangled name is left out of the list (asked for by this project: 76 of 183 lines to review were old ones
with another number). A name that the source chose keeps its own.

## 87f6dffe3ce3f27367352ee895471eed66fe138a

From: 465162c272e82bea3792550a0972091193eecafc
Ran: read the whole change under `tools/rust/*/src` and the README files; installed them with `cargo install --locked`; ran
each on this tree, and `prove-checks --applies-only` with the quick steps as before and as they are now.
Found: no network use and no `unsafe`; what they write is where it was. `prove-checks` hands the names of changed files to the command of a
quick step, as arguments and without a shell, each beginning with `./`. A gate that ran out of time is called that (asked for by this project). `panic-sites
--record` marks each line it adds as unreviewed, and `--check` refuses while one is left: take the marks away after the review that docs/panics.md tells of.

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
