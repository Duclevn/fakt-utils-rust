import com.facturxutils.core.*;
import java.nio.file.*;
import java.util.*;
import org.apache.pdfbox.Loader;
import org.apache.pdfbox.pdmodel.encryption.*;

public class FeatureProbe {
    static FacturxService service = new FacturxService();
    static Path work = Path.of("target/feature");
    static Path inputs = Path.of("tools/feature-parity");
    static void validate(Path path) {
        var r = service.validatePdf(path);
        var codes = new TreeSet<String>();
        for (var i : r.issues())
            if (i.layer() == ValidationLayer.KALTBLUT || i.severity() != Severity.INFO)
                codes.add(i.layer()+":"+i.severity()+":"+i.code());
        System.out.println(path.getFileName()+"\t"+!r.hasBlockingErrors()+"\t"+String.join(",",codes));
    }
    public static void main(String[] args) throws Exception {
        var base = Files.readAllBytes(inputs.resolve("base.xml"));
        var pdf = work.resolve("pdf");
        switch (args[0]) {
        case "create":
            Files.createDirectories(pdf);
            var fx = service.convertToFacturx(base, work);
            Files.write(pdf.resolve("good.pdf"),fx);
            for (String password : List.of("", "private")) {
                try (var doc = Loader.loadPDF(fx)) {
                    doc.protect(new StandardProtectionPolicy("owner",password,new AccessPermission()));
                    doc.save(pdf.resolve("encrypted"+password+".pdf").toFile());
                }
            }
            break;
        case "convert":
        case "redact":
            var folder=work.resolve(args[1]);
            try(var files=Files.list(folder)) {
                for(var file:files.sorted().toList()) {
                    if(!file.toString().endsWith(".xml")) continue;
                    byte[] xml=Files.readAllBytes(file);
                    String name=file.getFileName().toString();
                    boolean ubl=service.isUblSyntax(xml);
                    if(!ubl && !service.isCiiSyntax(xml)) continue;
                    boolean redact=args[0].equals("redact");
                    byte[] result;
                    try {
                        result=redact?service.anonymizeXml(xml):ubl?service.convertUblToCiiContent(file,xml).xml():service.convertCiiToUblContent(file,xml).xml();
                    } catch(RuntimeException ex) {
                        System.out.println(name+"\t"+(ubl?"ubl":"cii")+"\trefused");
                        System.err.println(name+" refused");
                        continue;
                    }
                    Files.write(folder.resolve(name+".java"),result);
                    if(!redact) Files.writeString(folder.resolve(name+".loss"),String.join("\n",service.contentLostByConversion(xml,result)));
                    System.out.println(name+"\t"+(ubl?"ubl":"cii")+"\tok");
                }
            }
            break;
        case "write":
            var out = Files.createDirectories(work.resolve("jout"));
            var edited = Files.readString(inputs.resolve("base.xml")).replace("INV-2026-0042","EDIT-542").getBytes(java.nio.charset.StandardCharsets.UTF_8);
            Files.write(work.resolve("edit.xml"),edited);
            for (var name : List.of("fx","zug","ubl","anon","unsigned","invalid","good","xr","no-af","no-names","no-xmp","no-xml",
                    "bad-xml","bad-xmp","EF","UF","double-af","no-colour","file","rel-Invalid","rel-missing","FontFile2","ToUnicode",
                    "encrypted","encryptedprivate","s01_signature","s03_sigref_digest")) {
                var target = out.resolve(name+".pdf");
                Files.deleteIfExists(target);
                var source = pdf.resolve((name.equals("invalid")?"good":name)+".pdf");
                try {
                    switch(name) {
                        case "fx": Files.write(target,service.convertToFacturx(base,work)); break;
                        case "zug": Files.write(target,service.convertToZugferdXRechnung(Files.readAllBytes(work.resolve("xr.xml")),work)); break;
                        case "ubl": Files.write(target,service.convertToFacturx(Files.readAllBytes(work.resolve("xr.xml")),work)); break;
                        case "anon": Files.write(target,service.anonymizeToFacturx(base,work)); break;
                        case "unsigned": service.saveUnsignedFacturxCopy(pdf.resolve("s01_signature.pdf"),edited,target); break;
                        default:
                            Files.copy(source,target);
                            service.overwritePdf(target,name.equals("invalid")?"<bad/>".getBytes():edited);
                    }
                } catch(RuntimeException ex) {
                    if(Files.exists(target) && Files.mismatch(source,target)!=-1) throw ex;
                    Files.deleteIfExists(target);
                    System.out.println(target.getFileName()+"\trefused");
                    System.err.println(name+" "+ex.getMessage().lines().findFirst().orElse("").substring(0,Math.min(120,ex.getMessage().lines().findFirst().orElse("").length())));
                    continue;
                }
                validate(target);
                Files.write(out.resolve(name+".xml"),service.extractPrimaryXml(target));
            }
            break;
        case "xr":
            Files.write(pdf.resolve("xr.pdf"),service.convertToZugferdXRechnung(Files.readAllBytes(work.resolve("xr.xml")),work));
            break;
        case "validate":
            try(var files = Files.list(work.resolve(args[1]))) {
                for (var path : files.sorted().toList()) {
                    if(!path.toString().endsWith(".pdf")) continue;
                    validate(path);
                    var file=path.getFileName().toString();
                    if(args[1].equals("rout")) {
                        var xml=service.extractPrimaryXml(path);
                        if(!Arrays.equals(xml,Files.readAllBytes(work.resolve("jout").resolve(file.replace(".pdf",".xml")))))
                            throw new AssertionError("Embedded XML differs in "+file);
                        if(file.equals("anon.pdf")) {
                            for(var side:List.of("jout","rout")) {
                                try(var doc=Loader.loadPDF(work.resolve(side).resolve(file).toFile())) {
                                    var text=new org.apache.pdfbox.text.PDFTextStripper().getText(doc);
                                    Files.writeString(work.resolve(side).resolve("anon.txt"),text);
                                    if(!text.contains("ANONYMIZED") || text.matches("(?s).*(Dupont|Moreau|Claire Martin|INV-2026-0042|FR76300060|784301772).*"))
                                        throw new AssertionError("Check redacted page text in "+side);
                                }
                            }
                        }
                    }
                }
            }
            break;
        }
    }
}
