// What the reference application says about every invoice of a folder, one line each, and with "convert"
// what it makes of it in the other syntax: see mutations.mjs.
//
//   java -cp fakt-utils-cli.jar Verdicts.java FOLDER OUTPUT.tsv [convert]
import com.facturxutils.core.*;
import java.nio.file.*;
import java.util.*;
import java.util.stream.*;

class Verdicts {
    public static void main(String... args) throws Exception {
        List<Path> files;
        try (var all = Files.list(Path.of(args[0]))) {
            files = all.filter(p -> p.toString().endsWith(".xml") || p.toString().endsWith(".pdf")).sorted().toList();
        }
        var service = new FacturxService();
        boolean convert = args.length > 2;
        List<String> lines = files.parallelStream().map(file -> {
            String answer;
            if (file.toString().endsWith(".pdf")) return file.getFileName() + "\t" + ofPdf(service, file);
            if (convert) return file.getFileName() + "\t" + converted(service, file);
            var profile = file.getFileName().toString().startsWith("ctc-") ? ValidationProfile.FRANCE_CTC : ValidationProfile.DEFAULT;
            try {
                var report = service.validateXml(Files.readAllBytes(file), "test.xml", profile, "");
                answer = (report.hasBlockingErrors() ? "invalid" : "valid") + "\t" + report.issues().stream()
                        .filter(i -> i.blocking() || i.warning() || i.code().equals("RULES-NOT-RUN"))
                        .map(i -> i.layer() + " " + i.severity() + " " + i.code() + " " + i.location() + " " + i.message().replaceAll("\\s+", " "))
                        .collect(Collectors.joining(" \u2016 "));
            } catch (Exception | StackOverflowError e) {
                answer = "exception\t" + e;
            }
            return file.getFileName() + "\t" + answer;
        }).toList();
        Files.write(Path.of(args[1]), (String.join("\n", lines) + "\n").getBytes(java.nio.charset.StandardCharsets.UTF_8));
        System.exit(0);
    }

    static String ofPdf(FacturxService service, Path file) {
        try {
            var report = service.validatePdf(file);
            return (report.hasBlockingErrors() ? "invalid" : "valid") + "\t" + report.issues().stream()
                    .filter(i -> i.severity() != Severity.INFO).map(i -> i.severity() + " " + i.code() + " " + i.location())
                    .sorted().collect(Collectors.joining(" \u2016 "));
        } catch (Exception | StackOverflowError e) {
            return "exception\t" + e;
        }
    }

    static String converted(FacturxService service, Path file) {
        try {
            byte[] xml = Files.readAllBytes(file);
            boolean isCii = new String(xml, 0, Math.min(xml.length, 5000), java.nio.charset.StandardCharsets.UTF_8).contains("CrossIndustryInvoice");
            byte[] made = isCii ? service.convertCiiToUblContent(file, xml).xml() : service.convertUblToCiiContent(file, xml).xml();
            return "converted\t" + new String(made, java.nio.charset.StandardCharsets.UTF_8).replace("\\", "\\\\").replace("\r", "\\r").replace("\n", "\\n").replace("\t", "\\t");
        } catch (FacturxException e) {
            return "refused\t" + e.getCode() + "\t" + e.getMessage().replaceAll("\\s+", " ");
        } catch (Exception | StackOverflowError e) {
            return "exception\t" + e;
        }
    }
}
