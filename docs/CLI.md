# Command line

The installed app is a command line too. Add a command and no window opens:

```shell
fakt-utils validate invoice.xml
```

| Command | What it does |
| --- | --- |
| `inspect <invoice.pdf\|invoice.xml>` | Tells the format, the parties, the total and the result of the validation. |
| `extract <invoice.pdf> <xmlOut>` | Saves the XML embedded in a PDF. |
| `validate <invoice.pdf\|invoice.xml> [--rule-set-version <version>]` | Lists all findings and the rule set used. |
| `save <invoice.pdf\|invoice.xml> <editedXml>` | Puts the edited XML into the invoice file, which is **overwritten**. XML with validation errors is refused. |
| `anonymize <invoice.pdf\|invoice.xml> <copy.xml\|copy.pdf>` | Writes an anonymized copy and names what is left to check by hand. |
| `help`, `--version` | |

`fakt-utils invoice.xml` without a command opens the invoice in the window.

## Where it is

- **Windows**: `fakt-utils`, in a terminal opened after the installation. Setup adds the app's folder to your `Path`, unless you
  clear **Command fakt-utils in the terminal**. Then it is `& "$env:LOCALAPPDATA\Fakt-utils\fakt-utils"` in PowerShell.
- **Linux**, installed from the `.deb`: `fakt-utils`
- **macOS**: `/Applications/Fakt-utils.app/Contents/MacOS/fakt-utils`

On Windows, leave out the ending `.exe`: PowerShell and the command prompt do not wait for `fakt-utils.exe`, while the
short name starts `fakt-utils.com`, which waits and passes on the exit code.

In R2.5.1 Alpha 2 the command was `fakt-utils-editor`, and setup did not add it to the `Path`.

## Results

A command writes one line of JSON to standard output and ends with exit code 0. An invoice with errors is a result as
well: read `blockingCount`, not the exit code, to tell whether it is valid. When a command cannot do its work, it writes
`{"error":"…"}` to standard error and ends with exit code 2.

## Rules of another day

A rule set is chosen by the day it comes into force. To see how an invoice will be judged on a later day, set the
environment variable `FAKT_UTILS_REFERENCE_DATE` to it, such as `2027-01-01`. It counts for the window too, so remove it
afterwards. The `ruleSet` in the result names the version that was used.
