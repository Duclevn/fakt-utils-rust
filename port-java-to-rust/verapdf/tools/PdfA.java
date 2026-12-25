import com.helger.kaltblut.core.source.HybridSource;
import com.helger.kaltblut.core.validate.EHybridSeverity;
import com.helger.kaltblut.core.validate.HybridFinding;
import com.helger.kaltblut.verapdf.VeraPdfA3ValidatorSPI;
import java.io.ByteArrayInputStream;
import java.io.PrintStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.Objects;
import java.util.stream.Stream;
import org.verapdf.gf.foundry.VeraGreenfieldFoundryProvider;
import org.verapdf.pdfa.Foundries;
import org.verapdf.pdfa.PDFAParser;
import org.verapdf.pdfa.PDFAValidator;
import org.verapdf.pdfa.flavours.PDFAFlavour;
import org.verapdf.pdfa.results.TestAssertion;

/** Prints what Java says of PDFs, as examples/pdfa.rs prints what the port does. Arguments: files or folders, and "as=3a" to take all for PDF/A-3a. */
public class PdfA {
    public static void main(String[] args) throws Exception {
        List<Path> files = new ArrayList<>();
        String flavour = null;
        for (String arg : args) {
            if (arg.startsWith("as=")) {
                flavour = arg.substring(3);
            } else if (Files.isDirectory(Path.of(arg))) {
                try (Stream<Path> inside = Files.list(Path.of(arg))) {
                    inside.filter(p -> p.toString().toLowerCase().endsWith(".pdf")).forEach(files::add);
                }
            } else {
                files.add(Path.of(arg));
            }
        }
        files.sort(null);
        PrintStream out = new PrintStream(System.out, true, StandardCharsets.UTF_8);
        for (Path file : files) {
            String name = file.getFileName().toString();
            List<HybridFinding> findings;
            try {
                findings = flavour != null ? as(flavour, Files.readAllBytes(file)) : new VeraPdfA3ValidatorSPI().validatePdfA3(HybridSource.fromBytes(Files.readAllBytes(file)));
            } catch (Throwable t) {
                out.println(name + "\t-1\t" + t);
                continue;
            }
            out.println(name + "\t" + findings.size());
            for (HybridFinding f : findings)
                out.println(String.join("\t", name, f.getRuleID(), Objects.toString(f.getLocation(), ""), f.getMessage()));
        }
    }

    /** What the SPI does once it knows the flavour. */
    static List<HybridFinding> as(String id, byte[] pdf) {
        VeraGreenfieldFoundryProvider.initialise();
        PDFAFlavour flavour = PDFAFlavour.byFlavourId(id);
        List<HybridFinding> out = new ArrayList<>();
        try (PDFAParser parser = Foundries.defaultInstance().createParser(new ByteArrayInputStream(pdf), flavour);
                PDFAValidator validator = Foundries.defaultInstance().createValidator(flavour, false)) {
            for (TestAssertion a : validator.validate(parser).getTestAssertions())
                if (a.getStatus() == TestAssertion.Status.FAILED)
                    out.add(new HybridFinding("VERAPDF-" + a.getRuleId().getClause() + "-" + a.getRuleId().getTestNumber(), EHybridSeverity.ERROR, a.getMessage(),
                            a.getLocation() == null ? null : a.getLocation().getContext()));
        } catch (Exception e) {
            out.add(new HybridFinding("VERAPDF-ERROR", EHybridSeverity.ERROR,
                    "veraPDF validation could not be completed (" + e.getClass().getName() + "); PDF/A-3 conformance was not confirmed.", null));
        }
        return out;
    }
}
