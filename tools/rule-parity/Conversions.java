// What the reference application converts the altered invoices of a table to: writes the last column of
// crates/fakt-core/tests/data/conversions.tsv anew. crates/fakt-core/tests/conversion_java.rs holds Rust against it.
//
//   java -cp fakt-utils-cli.jar Conversions.java DATA-FOLDER OUTPUT.tsv
import com.facturxutils.core.*;
import java.nio.file.*;
import java.util.*;
import java.util.stream.*;

class Conversions {
    static final FacturxService SERVICE = new FacturxService();

    /** Each edit is "old=>new", where "a…b" stands for all from an a to the next b, and with only a line of its own. */
    static String edit(String xml, String edits) {
        for (String edit : edits.isEmpty() ? new String[0] : edits.split(" ;; ")) {
            String[] pair = edit.replace("\\n", "\n").split("=>", 2), ends = pair[0].split("…", 2);
            int start = xml.indexOf(ends[0]);
            if (start < 0) throw new IllegalArgumentException(edit);
            int end = ends.length == 1 ? start + ends[0].length() : xml.indexOf(ends[1], start) + ends[1].length();
            xml = xml.substring(0, start) + pair[1] + xml.substring(end);
        }
        return xml;
    }

    static String convert(String xml, boolean toUbl) {
        byte[] bytes = xml.getBytes(java.nio.charset.StandardCharsets.UTF_8);
        var file = Path.of("invoice.xml");
        return new String(toUbl ? SERVICE.convertCiiToUblContent(file, bytes).xml() : SERVICE.convertUblToCiiContent(file, bytes).xml(), java.nio.charset.StandardCharsets.UTF_8).replace("\r", "");
    }

    public static void main(String... args) throws Exception {
        var out = new ArrayList<String>();
        var bases = new HashMap<String, String>();
        bases.put("ubl", Files.readString(Path.of(args[0], "complete-ubl-invoice.xml")).replace("\r", ""));
        bases.put("cii", convert(bases.get("ubl"), false));
        for (String line : Files.readAllLines(Path.of(args[0], "conversions.tsv"))) {
            String[] row = line.split("\t", -1);
            String source = edit(bases.get(row[0]), row[1]);
            if (row[2].startsWith("base ")) {
                bases.put(row[2].substring(5), source);
                out.add(row[0] + "\t" + row[1] + "\t" + row[2]);
                continue;
            }
            boolean toUbl = source.contains("CrossIndustryInvoice");
            String answer;
            try {
                var known = new HashSet<>(List.of(convert(bases.get(row[0]), toUbl).split("\n")));
                answer = "converted: " + convert(source, toUbl).lines().filter(l -> !known.contains(l)).map(String::trim).collect(Collectors.joining(" "));
            } catch (FacturxException e) {
                answer = "refused: " + e.getCode();
            }
            out.add(row[0] + "\t" + row[1] + "\t" + answer);
        }
        Files.write(Path.of(args[1]), (String.join("\n", out) + "\n").getBytes(java.nio.charset.StandardCharsets.UTF_8));
        System.exit(0);
    }
}
