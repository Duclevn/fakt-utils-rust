// What Java's rule sets say about documents, each asked directly and not chosen by the document: see rulesets.mjs.
//
//   java -cp fakt-utils-cli.jar RuleSets.java roots LIST.tsv OUTPUT.tsv    which rule sets know the document's root
//   java -cp fakt-utils-cli.jar RuleSets.java schema LIST.tsv OUTPUT.tsv   whether the first step takes the document
//   java -cp fakt-utils-cli.jar RuleSets.java run LIST.tsv OUTPUT.tsv      every step's verdict and findings
//
// LIST.tsv: rule set, file. With "roots" the files alone.
import com.facturxutils.core.internal.VesRegistries;
import com.helger.phive.api.execute.ValidationExecutionManager;
import com.helger.phive.api.executorset.IValidationExecutorSet;
import com.helger.phive.xml.source.*;
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import java.util.*;
import java.util.stream.*;
import javax.xml.parsers.DocumentBuilderFactory;

class RuleSets {
    public static void main(String... args) throws Exception {
        var sets = new LinkedHashMap<String, IValidationExecutorSet<IValidationSourceXML>>();
        var all = VesRegistries.create();
        for (var v : all.getAll()) {
            // Of the national rule sets only what the app offers on the reference day is in Rust.
            String group = v.getID().getGroupID();
            if (!VesRegistries.isNational(group)
                    || VesRegistries.offered(VesRegistries.versions(all, group, v.getID().getArtifactID()), VesRegistries.referenceDate()).contains(v))
                sets.put(v.getID().getAsSingleID(), v);
        }
        var list = Files.readAllLines(Path.of(args[1]));
        Stream<String> lines;
        if (args[0].equals("roots")) {
            lines = sets.keySet().stream().flatMap(id -> list.stream().map(file -> {
                try {
                    var first = ValidationExecutionManager.executeValidation(sets.get(id), source(file)).iterator().next();
                    boolean known = first.getErrorList().stream().map(e -> e.getErrorText(Locale.ENGLISH))
                            .noneMatch(text -> text.contains("cvc-elt.1") || text.contains("number of result nodes"));
                    return id + "\t" + file + "\t" + known;
                } catch (Exception e) {
                    return id + "\t" + file + "\t" + e;
                }
            }));
        } else if (args[0].equals("schema")) {
            lines = list.parallelStream().map(line -> {
                var f = line.split("\t");
                try {
                    var first = new ValidationExecutionManager<>(List.of(sets.get(f[0]).getAllExecutors().get(0)));
                    return line + "\t" + first.executeFastValidation(source(f[1]), com.helger.phive.api.execute.ValidationContext.createDefault()).isValid();
                } catch (Exception e) {
                    return line + "\t" + e.toString().replaceAll("\\s+", " ");
                }
            });
        } else {
            lines = list.parallelStream().map(line -> {
                var f = line.split("\t");
                return line + "\t" + answer(sets.get(f[0]), f[1]);
            });
        }
        Files.write(Path.of(args[2]), (String.join("\n", lines.toList()) + "\n").getBytes(StandardCharsets.UTF_8));
        System.exit(0);
    }

    static IValidationSourceXML source(String file) throws Exception {
        return ValidationSourceXML.create("test.xml", DocumentBuilderFactory.newDefaultNSInstance().newDocumentBuilder().parse(Path.of(file).toFile()));
    }

    static String answer(IValidationExecutorSet<IValidationSourceXML> set, String file) {
        try {
            var steps = new ArrayList<String>();
            for (var step : ValidationExecutionManager.executeValidation(set, source(file))) {
                var findings = new TreeSet<String>();
                for (var e : step.getErrorList())
                    findings.add(e.getErrorLevel().getID() + " " + Objects.toString(e.getErrorID(), "-") + " " + Objects.toString(e.getErrorFieldName(), "-")
                            + " " + Objects.toString(e.getErrorText(Locale.ENGLISH), "").replaceAll("\\s+", " ").strip());
                steps.add(step.getValidity().name() + " \u2016 " + String.join(" \u2016 ", findings));
            }
            return String.join("\t", steps);
        } catch (Exception | StackOverflowError e) {
            return "exception " + e.toString().replaceAll("\\s+", " ");
        }
    }
}
