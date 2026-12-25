# The rule data

The registry of rule sets lives in Java code (`EN16931Validation.initEN16931` and friends), so `DumpRegistry.java` reads it by
running that code, and `cargo xtask rules-pack` makes `data/frames/` and `src/generated.rs` of its answer, following each
XSD's imports to the schema documents it needs. `node tools/upstream/upstream.mjs data` does both:
[docs/UPSTREAM.md](../../../docs/UPSTREAM.md) has the steps for a new release.

If phive changes how it runs rules (not only which rules), port that change to `helger-phive` by hand; the comparisons of
`verify` show where the answers differ.
