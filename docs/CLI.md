# Command line

From R2.5.1 Alpha 2 on, the installed app is a command line too. Add a command and no window opens:

```shell
fakt-utils-editor validate invoice.xml
```

| Command | What it does |
| --- | --- |
| `inspect <invoice.pdf\|invoice.xml>` | Tells the format, the parties, the total and the result of the validation. |
| `extract <invoice.pdf> <xmlOut>` | Saves the XML embedded in a PDF. |
| `validate <invoice.pdf\|invoice.xml> [--rule-set-version <version>]` | Lists all findings and the rule set used. |
| `save <invoice.pdf\|invoice.xml> <editedXml>` | Puts the edited XML into the invoice file, which is **overwritten**. XML with validation errors is refused. |
| `anonymize <invoice.pdf\|invoice.xml> <copy.xml\|copy.pdf>` | Writes an anonymized copy and names what is left to check by hand. |
| `help`, `--version` | |

`fakt-utils-editor invoice.xml` without a command opens the invoice in the window.

## Where it is

- **Linux**, installed from the `.deb`: `fakt-utils-editor`
- **macOS**: `/Applications/Fakt-utils.app/Contents/MacOS/fakt-utils-editor`
- **Windows**, in PowerShell: `& "$env:LOCALAPPDATA\Fakt-utils\fakt-utils-editor" validate invoice.xml`

Setup does not change the `PATH` of Windows. To use the short name, add `%LOCALAPPDATA%\Fakt-utils` to it under **Edit
environment variables for your account**. Leave out the ending `.exe`: PowerShell and the command prompt do not wait
for `fakt-utils-editor.exe`, while the short name starts `fakt-utils-editor.com`, which waits and passes on the exit code.

## Results

A command writes one line of JSON to standard output and ends with exit code 0. An invoice with errors is a result as
well: read `blockingCount`, not the exit code, to tell whether it is valid. When a command cannot do its work, it writes
`{"error":"…"}` to standard error and ends with exit code 2.

## Rules of another day

A rule set is chosen by the day it comes into force. To see how an invoice will be judged on a later day, set the
environment variable `FAKT_UTILS_REFERENCE_DATE` to it, such as `2027-01-01`. It counts for the window too, so remove it
afterwards. The `ruleSet` in the result names the version that was used.
