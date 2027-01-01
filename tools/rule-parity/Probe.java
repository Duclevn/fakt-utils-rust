import com.facturxutils.core.*;
import com.facturxutils.core.internal.VesRegistries;
import com.helger.phive.xml.xsd.ValidationExecutorXSD;
import com.helger.phive.xml.schematron.ValidationExecutorSchematron;
import com.sun.org.apache.xerces.internal.jaxp.validation.XSGrammarPoolContainer;
import com.sun.org.apache.xerces.internal.impl.xs.SchemaGrammar;
import java.nio.file.*;
import java.util.*;
import java.util.zip.*;
import java.security.MessageDigest;

public class Probe {
    static String sha(byte[] b) throws Exception {
        return HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(b));
    }
    static void scan(Path jar, Path repo) throws Exception {
        try (var zip = new ZipFile(jar.toFile())) {
            for (var entry : Collections.list(zip.entries())) {
                String path = entry.getName();
                if (repo != null && path.startsWith("META-INF/maven/com.helger") && path.endsWith("/pom.properties")) {
                    var p = new Properties();
                    p.load(zip.getInputStream(entry));
                    String g = p.getProperty("groupId"), a = p.getProperty("artifactId"), v = p.getProperty("version");
                    if (a.matches("phive-.*|ph-xsds-.*|ph-ubl.*|ph-cii-.*|ph-ebinterface|ph-fatturapa|ddd.*|ph-schematron-.*|ph-sbdh|peppol-.*-datatypes")) {
                        System.out.println("gav\t" + g + ":" + a + ":" + v);
                        scan(repo.resolve(g.replace('.','/')+"/"+a+"/"+v+"/"+a+"-"+v+".jar"), null);
                    }
                }
                if (path.matches("(?i).+\\.(sch|xslt?|xsd)$|external/schematron/.+\\.xml|.*(syntaxes|value-providers)\\.xml")) {
                    byte[] bytes = zip.getInputStream(entry).readAllBytes();
                    System.out.println("file\t"+jar.getFileName()+"\t"+path+"\t"+sha(bytes));
                    if (repo!=null && path.endsWith(".xslt")) {
                        String xml = new String(bytes, java.nio.charset.StandardCharsets.UTF_8);
                        var refs = java.util.regex.Pattern.compile("(?:document|doc)\\s*\\(\\s*['\"]([^'\"]+)['\"]").matcher(xml);
                        while (refs.find()) System.out.println("ref\t"+path+"\t"+refs.group(1));
                        if (xml.matches("(?s).*<xsl:(?:import|include)\\s.*"))
                            System.out.println("include\t"+path);
                    }
                }
            }
        }
    }

    /** Of the national rule sets only what the app offers on the reference day is in Rust. */
    static boolean offered(com.helger.phive.api.executorset.ValidationExecutorSetRegistry<com.helger.phive.xml.source.IValidationSourceXML> all, com.helger.phive.api.executorset.IValidationExecutorSet<com.helger.phive.xml.source.IValidationSourceXML> v) {
        String group = v.getID().getGroupID();
        return !VesRegistries.isNational(group)
            || VesRegistries.offered(VesRegistries.versions(all, group, v.getID().getArtifactID()), VesRegistries.referenceDate()).contains(v);
    }

    static void registry() throws Exception {
        System.out.println("gav\tnet.sf.saxon:Saxon-HE:"+net.sf.saxon.Version.getProductVersion());
        var all = VesRegistries.create();
        for (var v : all.getAll()) {
            if (!offered(all, v)) continue;
            String id = v.getID().getAsSingleID();
            for (var e : v.getAllExecutors()) {
                var a = e.getValidationArtefact();
                var path = a.getRuleResourcePath();
                var meta = new TreeSet<String>();
                var inner = e;
                if (e instanceof com.helger.phive.xml.partial.ValidationExecutorPartial p) {
                    var context = p.getPartialContext();
                    if (context.getMinNodeCount()!=1 || context.getMaxNodeCount()!=1 || p.getPrerequisite()!=null)
                        throw new Error("unsupported partial context "+context);
                    meta.add("partial="+context.getXPath());
                    context.getNamespaceContext().getPrefixToNamespaceURIMap().forEach((k,u)->{
                        if (context.getXPath().contains("/"+k+":")) meta.add("partial-ns:"+k+"="+u);
                    });
                    inner = p.getWrappedExecutor();
                }
                if (inner instanceof ValidationExecutorXSD x) {
                    var schema = (XSGrammarPoolContainer) Objects.requireNonNull(x.getSchemaProvider().get(), path);
                    for (var grammar : schema.getGrammarPool().retrieveInitialGrammarSet("http://www.w3.org/2001/XMLSchema")) {
                        for (String loc : ((SchemaGrammar)grammar).getDocumentLocations())
                            meta.add(loc.replaceFirst("^.*?((?:external/|schemas/).*)$", "$1"));
                    }
                    if (meta.isEmpty()) throw new Error(path);
                    if (x.getPrerequisite()!=null) meta.add("if="+x.getPrerequisite().getXPath());
                } else if (inner instanceof ValidationExecutorSchematron s) {
                    if (s.getPrerequisite()!=null) {
                        meta.add("if="+s.getPrerequisite().getXPath());
                        s.getPrerequisite().getNamespaceContext().getPrefixToNamespaceURIMap()
                            .forEach((k,u)->meta.add("ns:"+k+"="+u));
                    }
                    s.getAllCustomErrorDetails().forEach((k,d)->meta.add(k+"="+d.getErrorLevel().getID()));
                    if (s.getPhase()!=null || !s.getAllParameters().isEmpty()) throw new Error(path);
                } else throw new Error(path);
                System.out.println(String.join("\t","exec",id,""+VesRegistries.validFrom(v),""+v.getStatus().isDeprecated(),
                    path,""+e.isStopValidationOnError(),String.join("|",meta)));
            }
        }
    }

    static void validate(Path dir) throws Exception {
        var service = new FacturxService();
        for (String line : Files.readAllLines(dir.resolve("cases.tsv"))) {
            var f = line.split("\t",-1);
            System.setProperty(VesRegistries.REFERENCE_DATE_PROPERTY,f[1]);
            byte[] bytes = Files.readAllBytes(dir.resolve(f[0]+".xml"));
            var report = service.validateXml(bytes,"test.xml",ValidationProfile.valueOf(f[2]),f[3]);
            var codes = new TreeSet<String>();
            var routes = new TreeSet<String>();
            RuleSetVersions.of(report).ifPresent(v -> {
                routes.add("used="+v.usedVesId());
                if (!v.defaultVersion().equals(v.usedVersion())) routes.add("default="+v.defaultVersion());
            });
            for (var i : report.issues()) {
                if (i.code().endsWith("VESID")) routes.add(i.code()+"="+i.message());
                if (i.blocking() || i.warning() || i.code().equals("RULES-NOT-RUN"))
                    codes.add(i.layer()+":"+i.severity()+":"+i.code());
                if (i.blocking() || i.warning())
                    System.err.println(f[0]+"\t"+i.artefact()+"\t"+i.code()+"\t"+i.severity()+"\t"+i.message().replaceAll("\\s+"," "));
            }
            System.out.println(String.join("\t",f[0],sha(bytes),""+!report.hasBlockingErrors(),
                routes.isEmpty()?"-":String.join(",",routes),codes.isEmpty()?"-":String.join(",",codes)));
        }
    }

    static void envelopes(Path dir) throws Exception {
        var registry = VesRegistries.create();
        var parser = javax.xml.parsers.DocumentBuilderFactory.newDefaultNSInstance().newDocumentBuilder();
        for (String row : Files.readAllLines(dir.resolve("envelopes.tsv"))) {
            var f = row.split("\t");
            var ves = registry.getAll().stream().filter(v -> v.getID().getAsSingleID().equals(f[1])).findFirst().orElseThrow();
            var xml = Files.readAllBytes(dir.resolve(f[0]+".xml"));
            var doc = parser.parse(new java.io.ByteArrayInputStream(xml));
            var source = com.helger.phive.xml.source.ValidationSourceXML.create("test.xml", doc);
            var steps = new StringJoiner("\t");
            for (var r : com.helger.phive.api.execute.ValidationExecutionManager.executeValidation(ves, source)) {
                var ids = new TreeSet<String>();
                for (var error : r.getErrorList())
                    ids.add(error.getErrorLevel().getID()+":"+Objects.toString(error.getErrorID(), "-"));
                steps.add(r.getValidity().name()+"["+String.join(",",ids)+"]");
            }
            System.out.println(row+"\t"+sha(xml)+"\t"+steps);
        }
    }

    public static void main(String[] args) throws Exception {
        if (args[0].equals("scan")) {
            scan(Path.of(args[1]),Path.of(args[3]));
            scan(Path.of(args[2]),null);
            registry();
        } else if (args[0].equals("envelopes")) envelopes(Path.of(args[1]));
        else validate(Path.of(args[0]));
    }
}
