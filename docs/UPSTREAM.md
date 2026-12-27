# Keeping up with the Java libraries

Most of the app's logic is ported from Philip Helger's Java libraries and a few others (veraPDF, Mustang, zxing…). When one of
them has a new version, follow the steps below. One tool does the work:

```
node tools/upstream/upstream.mjs <command>
```

It needs Node 24, JDK 25 (set `JAVA_HOME`), git, Python 3 and the Java app's source in `../Fakt-utils-release` (or set
`PARITY_JAVA`). The tool works in `target/upstream`. Only `data` (without `--check`) and `verify --record` change files of the
project.

## Two files to know

- [UPSTREAM.toml](../port-java-to-rust/UPSTREAM.toml) says which library, which version, and where its Rust counterpart is. Each
  library is of one or more kinds:

  | Kind | Meaning | With a new version |
  |---|---|---|
  | `data` | Files or tables taken from Java as they are (rule sets, code lists, veraPDF's tables) | The tool makes them again |
  | `code` | Logic ported to Rust by hand | Read what changed, then change the Rust code |
  | `engine` | Rust has an engine of its own for the same standard (Saxon, Xerces, PDFBox, JAXB) | Nothing to port; run the comparisons again |

- [classes.tsv](../port-java-to-rust/classes.tsv) says which Rust file each Java class went to, or why it was not ported.

## Steps

**1. See what is new.**

```
node tools/upstream/upstream.mjs status
```

A line with `hold` is a version left out on purpose, with the reason.

**2. Look at the changes in the Java code** (kind `code` only).

```
node tools/upstream/upstream.mjs diff kaltblut
```

This downloads the source of both versions, writes the difference to `target/upstream/<name>-<old>-<new>.diff` and lists each
changed class with the Rust file to look at. New classes that are not in `classes.tsv` are listed apart.

**3. Build the Java app with the new version**, to have something to compare with.

```
node tools/upstream/upstream.mjs java phive-rules=5.1.5
```

The Java app is copied to `target/upstream`; the original folder is not touched. The tool then says which other libraries changed
version along with it.

**4. Change the version in `UPSTREAM.toml`**, also of the libraries that step 3 named.

**5. Make the data again.**

```
node tools/upstream/upstream.mjs data
```

**6. Change the Rust code** along the list of step 2, and add new classes to `classes.tsv`. Check with
`node tools/upstream/upstream.mjs classes`.

**7. Compare with Java again.**

```
node tools/upstream/upstream.mjs verify
```

This checks the data and runs every comparison with Java. It tells where the new Java answers differently from the answers on
record. Look at those differences; if they are right, record them with `verify --record` and run `cargo test --workspace`: a case
fails where Rust does not follow Java yet.

**8. Compare more widely** after large changes. These commands take long and use only two processor cores:

```
node tools/rule-parity/mutations.mjs <folder with invoices>
node tools/rule-parity/mutations.mjs <folder with invoices> --convert
```

They break real invoices in thousands of ways and ask both Java and Rust. For PDFs see
[verapdf/README.md](../port-java-to-rust/verapdf/README.md).

The principle: **Rust must not accept an invoice that Java refuses.** Do not release while there is such a difference.

## A new version of the Java app

Change `version`, `tag` and `day` of `[java-app]`, look at the changes with `git diff` between the two tags in the Java repository, and
continue from step 3 (`java` without a library's name). `day` is the day the versions of the national rules are counted for:
Java offers those not yet in force, the one in force and the one before it, and only these are packed. Raise it with each
release, and run `data` again.

## Slint

The window is made with Slint. Its renderer has a changed copy in `vendor/` that draws text as sharp as ClearType;
[vendor/README.md](../vendor/README.md) says how to raise its version.
