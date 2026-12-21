# Updating the rule data

The registry of rule sets lives in Java code (`EN16931Validation.initEN16931` and friends), so
it is read by running that code once, and everything else is generated from its output.

1. Download the new phive-rules jars (`phive-rules-en16931`, `-peppol`, `-xrechnung`,
   `-zugferd`, `-france`) with their dependencies, and unpack the `external/` and `schemas/`
   folders of every jar into one folder:

   ```sh
   for j in javadeps/*.jar; do unzip -qo "$j" 'external/*' 'schemas/*' -d rules; done
   ```

2. Dump the registry: `javac -cp "javadeps/*" DumpRegistry.java && java -cp ".:javadeps/*" DumpRegistry > registry.json`.
3. Generate the data: `cargo xtask rules-pack registry.json rules`. It rewrites `data/frames/`
   and `src/generated.rs`, following each XSD's imports to the schema documents it needs.
4. Update the version in `port-java-to-rust/UPSTREAM.toml`, run the tests and the comparison in
   `tools/java-oracle`.

If phive changes how it runs rules (not only which rules), port that change to `helger-phive`
by hand; the comparison shows where the output differs.
