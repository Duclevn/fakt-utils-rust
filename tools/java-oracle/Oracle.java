package com.facturxutils.cli;

import com.facturxutils.core.*;
import com.facturxutils.core.internal.*;
import java.io.*;
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import java.math.BigDecimal;
import java.time.LocalDate;
import java.util.*;

public final class Oracle {
    static final FacturxService S = new FacturxService();

    /** The language of the pages, the fourth column of a line; English without it. */
    static Locale language(String[] p) {
        return p.length > 3 ? Locale.forLanguageTag(p[3]) : Locale.ENGLISH;
    }

    public static void main(String[] a) throws Exception {
        BufferedReader in = new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8));
        String line;
        while ((line = in.readLine()) != null) {
            String[] p = line.split("\t");
            String out;
            if (p[0].equals("vispdf") || p[0].equals("tofx") || p[0].equals("toxr") || p[0].equals("anonfx")) {
                try {
                    byte[] src = Files.readAllBytes(Path.of(p[1]));
                    FacturxService pages = new FacturxService(language(p));
                    byte[] pdf = switch (p[0]) {
                        case "tofx" -> pages.convertToFacturx(src, null);
                        case "toxr" -> pages.convertToZugferdXRechnung(src, null);
                        case "anonfx" -> pages.anonymizeToFacturx(src);
                        default -> pages.visualizeXmlIntoPdf(src);
                    };
                    Files.write(Path.of(p[2]), pdf);
                } catch (Throwable t) {
                    Files.writeString(Path.of(p[2]), "ERROR: " + t.getMessage(), StandardCharsets.UTF_8);
                }
                continue;
            }
            try {
                out = run(p);
            } catch (Throwable t) {
                out = "ERROR: " + t.getClass().getSimpleName() + ": " + t.getMessage();
            }
            Files.writeString(Path.of(p[2]), out, StandardCharsets.UTF_8);
        }
    }

    static String run(String[] p) throws Exception {
        String cmd = p[0];
        if (cmd.equals("testinvall")) return testInvAll(Path.of(p[1]));
        byte[] in = Files.readAllBytes(Path.of(p[1]));
        switch (cmd) {
            case "pretty": return S.prettyPrintXml(in);
            case "decode": return XmlSupport.decode(in);
            case "u2c": return new String(S.convertUblToCiiContent(Path.of(p[1]), in).xml(), StandardCharsets.UTF_8);
            case "c2u": return new String(S.convertCiiToUblContent(Path.of(p[1]), in).xml(), StandardCharsets.UTF_8);
            case "pep": {
                PeppolService P = new PeppolService();
                StringBuilder b = new StringBuilder();
                for (PeppolEndpointCandidate e : P.findEndpoints(in)) {
                    String st = switch (e.state()) { case ELIGIBLE -> "Eligible"; case MISSING -> "Missing"; case MISSING_SCHEME -> "MissingScheme"; case EMAIL -> "Email"; case INVALID_SCHEME -> "InvalidScheme"; case NON_REGISTRABLE -> "NonRegistrable"; case INVALID_VALUE -> "InvalidValue"; };
                    b.append(e.party().label()).append('|').append(e.address()).append('|').append(e.scheme()).append('|').append(e.schemeName()).append('|').append(st).append('|').append(e.participantId() == null ? "" : e.participantId().displayValue()).append('|').append(e.message()).append('\n');
                }
                String dt = P.determineDocumentTypeIdentifier(in);
                b.append(dt).append('\n').append(P.determineProcessIdentifier(in)).append('\n').append(PeppolDocumentTypeFormatter.format(dt));
                return b.toString();
            }
            case "vissub": return visSub(in, language(p));
            case "visast": return visAst(in, language(p));
            case "anon": return new String(S.anonymizeXml(in), StandardCharsets.UTF_8);
            case "u2closs": { byte[] c = S.convertUblToCiiContent(Path.of(p[1]), in).xml(); return String.join("\n", S.contentLostByConversion(in, c)); }
            case "c2uloss": { byte[] c = S.convertCiiToUblContent(Path.of(p[1]), in).xml(); return String.join("\n", S.contentLostByConversion(in, c)); }
            default: throw new IllegalArgumentException(cmd);
        }
    }

    /** The invoice and the context that XmlVisualizationSupport.render draws it with. */
    static String visRead(byte[] xml, Locale language,
        java.util.function.BiFunction<com.helger.phlox.api.model.PhloxInvoice, com.helger.phlox.pdf.PdfRenderContext, String> then) throws Exception {
        org.w3c.dom.Document document = XmlSupport.parse(xml);
        String root = document.getDocumentElement().getLocalName();
        boolean ubl = ("urn:oasis:names:specification:ubl:schema:xsd:" + root + "-2").equals(document.getDocumentElement().getNamespaceURI())
            && ("Invoice".equals(root) || "CreditNote".equals(root));
        // ebInterface, FatturaPA and KSeF are drawn by the app's own readers, since Java 2.5.5. A file can hold several invoices.
        java.util.List<?> national = nationalPages(document, language);
        if (national != null) {
            var drawn = new ArrayList<String>();
            for (Object page : national) drawn.add(visPage(document, root, page, language, then));
            return String.join("\n=====\n", drawn);
        }
        if (!"CrossIndustryInvoice".equals(root) && !ubl)
            return "NO-OUTPUT";
        return visPage(document, root, null, language, then);
    }

    static String visPage(org.w3c.dom.Document document, String root, Object national, Locale language,
        java.util.function.BiFunction<com.helger.phlox.api.model.PhloxInvoice, com.helger.phlox.pdf.PdfRenderContext, String> then) throws Exception {
        com.helger.phlox.api.watermark.PhloxProgramWatermark.setInstance(null);
        com.helger.phlox.theme.PhloxTheme theme;
        try (var input = XmlVisualizationSupport.class.getResourceAsStream("visualization-theme.json")) {
            theme = com.helger.phlox.theme.PhloxThemeReader.read(input, null);
        }
        boolean uae = "urn:peppol:pint:billing-1@ae-1".equals(specification(document)) || "urn:peppol:pint:selfbilling-1@ae-1".equals(specification(document));
        Class<?> type = Class.forName("com.facturxutils.core.internal.VisualizationLabels");
        var make = type.getDeclaredConstructor(Locale.class, boolean.class, boolean.class);
        make.setAccessible(true);
        Object labels = make.newInstance(language, true, uae);
        var locale = type.getDeclaredMethod("locale");
        locale.setAccessible(true);
        var ctx = new com.helger.phlox.pdf.PdfRenderContext().applyTheme(theme).setLocale((Locale) locale.invoke(labels))
            .setLabelResolver((com.helger.phlox.api.i18n.IPhloxLabelResolver) labels);
        var errors = new com.helger.diagnostics.error.list.ErrorList();
        var m = XmlVisualizationSupport.class.getDeclaredMethod("read", org.w3c.dom.Document.class, String.class,
            com.helger.diagnostics.error.list.ErrorList.class);
        m.setAccessible(true);
        com.helger.phlox.api.model.PhloxInvoice invoice;
        try {
            if (national == null) {
                invoice = (com.helger.phlox.api.model.PhloxInvoice) m.invoke(null, document, root, errors);
            } else {
                invoice = (com.helger.phlox.api.model.PhloxInvoice) call(national, "invoice");
                var rename = type.getDeclaredMethod("rename", java.util.Map.class);
                rename.setAccessible(true);
                rename.invoke(labels, call(national, "labels"));
            }
        } catch (java.lang.reflect.InvocationTargetException e) {
            return "READ-FAILED: " + e.getCause();
        }
        StringBuilder err = new StringBuilder();
        for (var e : errors) if (e.isError()) err.append(e.getAsString(java.util.Locale.ROOT)).append("\n");
        if (invoice == null) return "NULL\n" + err;
        if (err.length() > 0) return "ERRORS\n" + err;
        var names = XmlVisualizationSupport.class.getDeclaredMethod("leaveOutRepeatedNames", com.helger.phlox.api.model.PhloxInvoice.class);
        names.setAccessible(true);
        names.invoke(null, invoice);
        if (uae) {
            var terms = Class.forName("com.facturxutils.core.internal.PintAeVisualization")
                .getDeclaredMethod("addTerms", org.w3c.dom.Document.class, com.helger.phlox.api.model.PhloxInvoice.class, type);
            terms.setAccessible(true);
            terms.invoke(null, document, invoice, labels);
        }
        return then.apply(invoice, ctx);
    }

    /** The NationalPages of a document in a version that the app knows, or null. */
    static java.util.List<?> nationalPages(org.w3c.dom.Document document, Locale language) throws Exception {
        Class<?> formats;
        try {
            formats = Class.forName("com.facturxutils.core.NationalFormat");
        } catch (ClassNotFoundException e) {
            return null;
        }
        var of = formats.getDeclaredMethod("of", org.w3c.dom.Document.class);
        of.setAccessible(true);
        Object format = of.invoke(null, document);
        if (format == null) return null;
        var root = document.getDocumentElement();
        var vesId = formats.getDeclaredMethod("vesId", org.w3c.dom.Element.class);
        vesId.setAccessible(true);
        if (((String) vesId.invoke(format, root)).isEmpty()) return null;
        var pages = formats.getDeclaredMethod("pages", org.w3c.dom.Element.class, Locale.class);
        pages.setAccessible(true);
        return (java.util.List<?>) pages.invoke(format, root, language);
    }

    static Object call(Object record, String component) throws Exception {
        var method = record.getClass().getDeclaredMethod(component);
        method.setAccessible(true);
        return method.invoke(record);
    }

    static String specification(org.w3c.dom.Document document) {
        for (var n = document.getDocumentElement().getFirstChild(); n != null; n = n.getNextSibling())
            if ("CustomizationID".equals(n.getLocalName())) return n.getTextContent().strip();
        return "";
    }

    static String visSub(byte[] xml, Locale language) throws Exception {
        return visRead(xml, language, (invoice, ctx) -> ((com.helger.phlox.template.PhloxTemplate) ctx.getTemplate()).renderSubstituted(invoice, ctx));
    }

    static String esc(String s) { return s == null ? "" : s.replace("\n", "\\n").replace("\uFDD0", "\u00a7"); }

    static void dumpNode(com.helger.phlox.template.ast.PhloxTemplateAst ast, org.commonmark.node.Node n, int depth, StringBuilder sb) {
        sb.append("  ".repeat(depth));
        String name = n.getClass().getSimpleName();
        if (n instanceof org.commonmark.node.Text t) sb.append("Text[").append(esc(t.getLiteral())).append("]");
        else if (n instanceof org.commonmark.node.Code t) sb.append("Code[").append(esc(t.getLiteral())).append("]");
        else if (n instanceof org.commonmark.node.HtmlInline t) sb.append("HtmlInline[").append(esc(t.getLiteral())).append("]");
        else if (n instanceof org.commonmark.node.HtmlBlock t) sb.append("HtmlBlock[").append(esc(t.getLiteral())).append("]");
        else if (n instanceof org.commonmark.node.FencedCodeBlock t) sb.append("FencedCodeBlock[").append(esc(t.getLiteral())).append("]");
        else if (n instanceof org.commonmark.node.IndentedCodeBlock t) sb.append("IndentedCodeBlock[").append(esc(t.getLiteral())).append("]");
        else if (n instanceof org.commonmark.node.Heading t) sb.append("Heading[").append(t.getLevel()).append("]");
        else if (n instanceof org.commonmark.node.OrderedList t) sb.append("OrderedList[").append(t.getMarkerStartNumber() == null ? 1 : t.getMarkerStartNumber()).append("]");
        else if (n instanceof org.commonmark.ext.gfm.tables.TableCell t) sb.append("TableCell[").append(t.getAlignment() == null ? "null" : t.getAlignment().name()).append("]");
        else if (n instanceof org.commonmark.node.Link t) sb.append("Link[").append(esc(t.getDestination())).append("|").append(esc(t.getTitle())).append("]");
        else if (n instanceof org.commonmark.node.Image t) sb.append("Image[").append(esc(t.getDestination())).append("|").append(esc(t.getTitle())).append("]");
        else if (n instanceof com.helger.phlox.template.ast.PhloxGroupNode t) sb.append("PhloxGroupNode[").append(t.isRow()).append("]");
        else if (n instanceof com.helger.phlox.template.ast.PhloxPageMarginNode t) sb.append("PhloxPageMarginNode[").append(t.isHeader()).append("]");
        else if (n instanceof com.helger.phlox.template.ast.PhloxPageNumberNode t) sb.append("PhloxPageNumberNode[").append(t.isPageCount()).append("]");
        else if (n instanceof com.helger.phlox.template.ast.PhloxSpanNode t) sb.append("PhloxSpanNode[").append(t.getTextColor() == null ? "null" : t.getTextColor()).append("|").append(t.getBackgroundColor() == null ? "null" : t.getBackgroundColor()).append("]");
        else sb.append(name);
        var cls = ast.getBlockClasses(n);
        if (!cls.isEmpty()) sb.append(" {").append(String.join(" ", cls)).append("}");
        sb.append("\n");
        for (var c = n.getFirstChild(); c != null; c = c.getNext()) dumpNode(ast, c, depth + 1, sb);
    }

    static String visAst(byte[] xml, Locale language) throws Exception {
        return visRead(xml, language, (invoice, ctx) -> {
            var ast = ((com.helger.phlox.template.PhloxTemplate) ctx.getTemplate()).renderAst(invoice, ctx);
            StringBuilder sb = new StringBuilder();
            dumpNode(ast, ast.getRoot(), 0, sb);
            return sb.toString();
        });
    }

    static String testInvAll(Path dir) throws Exception {
        Files.createDirectories(dir);
        StringBuilder log = new StringBuilder();
        for (TestInvoice.Country c : TestInvoice.Country.values()) {
            for (TestInvoice.Format f : c.formats()) {
                for (boolean cn : new boolean[]{false, true}) {
                    for (TestInvoice.Process pr : TestInvoice.processes(c, f, cn)) {
                        for (int variant = 0; variant < 3; variant++) {
                            List<TestInvoice.Line> lines = new ArrayList<>(c.sampleLines());
                            List<TestInvoice.Adjustment> adj = new ArrayList<>();
                            if (variant >= 1) {
                                adj.add(new TestInvoice.Adjustment(false, 0, new BigDecimal("12.5"), null));
                                adj.add(new TestInvoice.Adjustment(true, TestInvoice.Adjustment.WHOLE_INVOICE,
                                    new BigDecimal("7.35"), c.vatRates().getLast()));
                            }
                            if (variant == 2) {
                                lines.add(new TestInvoice.Line("Odd & <item> \"q\"", new BigDecimal("1.125"),
                                    new BigDecimal("3.3333"), c.vatRates().get(1)));
                                adj.add(new TestInvoice.Adjustment(false, TestInvoice.Adjustment.WHOLE_INVOICE,
                                    new BigDecimal("1"), c.vatRates().getFirst()));
                                adj.add(new TestInvoice.Adjustment(true, 2, new BigDecimal("0.99"), null));
                            }
                            String name = c + "_" + f + "_" + pr + "_" + (cn ? "CN" : "INV") + "_" + variant;
                            try {
                                TestInvoice t = new TestInvoice(c, f, pr, cn, "TI-" + variant + "/A",
                                    LocalDate.of(2026, 12, 8), cn ? "ORIG-1" : "", cn ? LocalDate.of(2026, 11, 2) : null,
                                    lines, adj);
                                Files.write(dir.resolve(name + ".xml"), S.createTestInvoice(t));
                                log.append(name).append(" ok\n");
                            } catch (Exception e) {
                                log.append(name).append(" ERROR: ").append(e.getMessage()).append('\n');
                            }
                        }
                    }
                }
            }
        }
        return log.toString();
    }
}
