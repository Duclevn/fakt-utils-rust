# helger-phive

Runs the rule sets that Helger's phive-rules ship, without Saxon.

phive-rules packages each Schematron already compiled to XSLT by the ISO skeleton. Those stylesheets
use a small, fixed part of XSLT (templates per pattern, `xsl:choose` asserts, `xsl:if` reports,
variables, `xsl:function`, `xsl:key`, `document()` for code lists). `CompiledSchematron` reads that
part into rules and runs them with `fakt-xpath`.

## Checked against Saxon

`examples/svrl.rs` prints the findings of one rule set for a file or a folder. On 2026-12-21 the
findings were compared line by line (id, flag, location, text) with Saxon-HE 13.1 running the same
stylesheets:

| Rule set (phive-rules 5.1.3) | Documents | Same findings | Both stopped with an error |
| --- | ---: | ---: | ---: |
| EN 16931 UBL 1.3.15 | 1,177 test fragments + 151 invoices | all | 0 |
| EN 16931 CII 1.3.15 | 24 + 193 | all | 3 |
| Peppol BIS Billing 2026.11 (UBL) | 1,177 + 149 | all | 2 |
| Factur-X / ZUGFeRD 2.5.2 MINIMUM, BASIC WL, BASIC, EN 16931, EXTENDED | 193 | all | 1–3 |
| France CTC 1.4.0.04 (CII, UBL, EXTENDED-CTC-FR, Factur-X EXTENDED) | 193 / 149 | all | 0–3 |

"Both stopped" means Saxon raised a dynamic error on that document too (for example
`normalize-space()` given two values); the app reports such a run as `FATAL`, as the Java app does.

All 215 stylesheets in phive-rules-en16931, -peppol, -zugferd and -france load.

