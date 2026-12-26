# Slint's software renderer, with ClearType

`i-slint-renderer-software` is version 1.19.1 from crates.io, used under the Slint Royalty-free licence like the
rest of Slint, with the changes made for Fakt-utils in December 2026, listed in `i-slint-renderer-software.patch`. `[patch.crates-io]` in the workspace's
`Cargo.toml` puts it in the place of the original.

The source in this folder is Slint's, not under the Apache licence of Fakt-utils: it stays under Slint's own three
licences, of which anyone may choose, the GNU General Public License 3.0 among them. Their texts are in
`i-slint-renderer-software/LICENSES`.

Slint draws text in shades of gray and does not fit it to the pixels, which looks soft beside other Windows
programs and the Java app. The changes add what Windows calls ClearType: the font's own instructions fit the
strokes to the rows of pixels, and a pixel's red, green and blue stripes are covered each on its own. Almost all
of it is in `lcd_text.rs`; the other places are marked "Fakt-utils". `crates/fakt-slint/src/smoothing.rs` turns
it on as Windows is set. Without that call the renderer draws as the original does.

## With a new version of Slint

1. Copy the new `i-slint-renderer-software` out of Cargo's registry over this one, without `Cargo.lock`,
   `Cargo.toml.orig` and the files that begin with a dot.
2. `git apply --directory=vendor/i-slint-renderer-software vendor/i-slint-renderer-software.patch`, and put in by
   hand what does not fit.
3. Raise the versions in `crates/fakt-slint/Cargo.toml` together.
4. Write the patch anew: `git diff --no-index` between the original and this folder.
5. Look at the text at 100%, 125% and 200%, in a light and in a dark theme.

If Slint gets this of its own, delete the folder, the `[patch.crates-io]` entry and `smoothing.rs`.
