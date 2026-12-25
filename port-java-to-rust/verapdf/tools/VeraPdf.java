import java.io.*;
import java.lang.reflect.*;
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import java.util.*;
import java.util.regex.Pattern;
import javax.xml.namespace.QName;
import org.verapdf.model.ModelHelper;
import org.verapdf.pdfa.flavours.PDFAFlavour;
import org.verapdf.pdfa.validation.profiles.*;

/** Writes the tables the Rust port of veraPDF works with: rules.tsv, model.tsv, xmp.tsv, fonts.tsv and cmaps.bin. Argument: the folder. */
public class VeraPdf {
    static final PDFAFlavour[] FLAVOURS = {PDFAFlavour.PDFA_3_A, PDFAFlavour.PDFA_3_B, PDFAFlavour.PDFA_3_U, PDFAFlavour.PDFA_4_F};

    static String esc(String s) {
        if (s == null) return "";
        return s.replace("\\", "\\\\").replace("\t", "\\t").replace("\r", "").replace("\n", "\\n");
    }

    static Object get(Object o, Class<?> c, String name) throws Exception {
        Field f = c.getDeclaredField(name);
        f.setAccessible(true);
        return f.get(o);
    }

    static int[] clause(String c) {
        return Character.isDigit(c.charAt(0)) ? Arrays.stream(c.split("[.-]")).mapToInt(Integer::parseInt).toArray() : new int[0];
    }

    static void write(String dir, String name, List<String> lines) throws IOException {
        Files.write(Path.of(dir, name), (String.join("\n", lines) + "\n").getBytes(StandardCharsets.UTF_8));
    }

    public static void main(String[] args) throws Exception {
        // One line for a rule that several flavours have.
        Map<String, String> shared = new LinkedHashMap<>();
        for (PDFAFlavour flavour : FLAVOURS) {
            ValidationProfile p = Profiles.getVeraProfileDirectory().getValidationProfileByFlavour(flavour);
            for (Rule r : p.getRules()) {
                boolean deferred = r.getDeferred() != null && r.getDeferred();
                shared.merge(String.join("\t", r.getObject(), r.getRuleId().getClause() + "-" + r.getRuleId().getTestNumber(),
                        deferred ? "deferred" : "", esc(r.getTest()), esc(r.getDescription())), flavour.getId(), (a, b) -> a + "," + b);
                check(r.getObject(), r.getTest());
            }
            for (Variable v : p.getVariables()) {
                shared.merge(String.join("\t", v.getObject(), v.getName(), "variable", esc(v.getValue()), esc(v.getDefaultValue())), flavour.getId(), (a, b) -> a + "," + b);
                check(v.getObject(), v.getValue());
            }
        }
        // Java goes through the rules of an object by hash codes that are others every time. Here: by clause.
        List<String> out = new ArrayList<>();
        shared.forEach((line, flavours) -> out.add(flavours + "\t" + line));
        out.sort(Comparator.comparing((String l) -> clause(l.split("\t")[2]), Arrays::compare).thenComparing(Comparator.naturalOrder()));
        write(args[0], "rules.tsv", out);

        out.clear();
        for (String type : new TreeSet<>(ModelHelper.getTypes())) {
            // What a type has itself comes first in its list, then what its parents have.
            List<String> parents = ModelHelper.getListOfSuperNames(type);
            List<String> properties = ModelHelper.getListOfProperties(type), links = ModelHelper.getListOfLinks(type);
            out.add(String.join("\t", type, parents.isEmpty() ? "" : parents.get(0), String.join(",", properties), String.join(",", links)));
        }
        write(args[0], "model.tsv", out);

        out.clear();
        String impl = "org.verapdf.model.tools.xmp.";
        Class<?> creator = Class.forName(impl + "SchemasDefinitionCreator"), definition = Class.forName(impl + "SchemasDefinition");
        Object schemas = creator.getMethod("getPredefinedSchemaDefinitionForPDFA_2_3", boolean.class).invoke(null, false);
        for (Map.Entry<?, ?> e : sorted((Map<?, ?>) get(schemas, definition, "properties")))
            out.add("P\t" + ((QName) e.getKey()).getNamespaceURI() + "\t" + ((QName) e.getKey()).getLocalPart() + "\t" + e.getValue());
        Object container = definition.getMethod("getValidatorsContainer").invoke(schemas);
        for (Map.Entry<?, ?> e : sorted((Map<?, ?>) get(container, container.getClass(), "validators"))) {
            Object v = e.getValue();
            Class<?> c = v.getClass();
            switch (c.getSimpleName()) {
                case "StructuredTypeValidator": {
                    String line = "S\t" + e.getKey() + "\t" + get(v, c, "childNamespaceURI");
                    for (Map.Entry<?, ?> f : sorted((Map<?, ?>) get(v, c, "childrenTypes"))) line += "\t" + f.getKey() + "=" + f.getValue();
                    out.add(line);
                    break;
                }
                case "SimpleTypeValidator":
                    out.add("M\t" + e.getKey() + "\t" + esc(((Pattern) get(v, c, "pattern")).pattern()));
                    break;
                default:
                    out.add("K\t" + e.getKey() + "\t" + c.getSimpleName());
            }
        }
        for (Object e : org.verapdf.xmp.XMPMetaFactory.getSchemaRegistry().getNamespaces().entrySet())
            out.add("N\t" + ((Map.Entry<?, ?>) e).getKey() + "\t" + ((String) ((Map.Entry<?, ?>) e).getValue()).replaceAll(":$", ""));
        write(args[0], "xmp.tsv", out);
        fonts(args[0]);
        cmaps(args[0]);
    }

    /** The encodings, glyph names and character collections, each list on a line of its own. */
    static void fonts(String dir) throws Exception {
        List<String> out = new ArrayList<>();
        String font = "org.verapdf.pd.font.";
        for (String list : new String[] {"truetype.TrueTypePredefined", "cff.CFFPredefined"}) {
            Class<?> c = Class.forName(font + list);
            for (Field f : c.getDeclaredFields()) {
                Object v = f.get(null);
                String name = list.substring(0, 1) + "." + f.getName() + "\t";
                if (v instanceof String[]) out.add(name + String.join(" ", (String[]) v));
                if (v instanceof int[]) out.add(name + String.join(" ", Arrays.stream((int[]) v).mapToObj(String::valueOf).toList()));
                if (v instanceof Map) out.add(name + String.join(" ", sorted((Map<?, ?>) v).stream().map(e -> e.getKey() + "=" + e.getValue()).toList()));
            }
        }
        for (String set : new String[] {"ZapfDingbats", "SymbolSet"}) {
            Class<?> c = Class.forName(font + (exists(font + set) ? "" : "type1.") + set);
            Set<?> names = (Set<?>) get(null, c, "glyphNames");
            out.add(set + "\t" + String.join(" ", names.stream().map(Object::toString).toList()));
        }
        for (String name : new String[] {"Courier-Bold", "Courier-BoldOblique", "Courier", "Courier-Oblique", "Helvetica", "Helvetica-Bold", "Helvetica-BoldOblique",
                "Helvetica-Oblique", "Symbol", "Times-Bold", "Times-BoldItalic", "Times-Italic", "Times-Roman", "ZapfDingbats"})
            out.add("standard\t" + name + "\t" + org.verapdf.pd.font.stdmetrics.StandardFontMetricsFactory.getFontMetrics(name).getEncodingScheme());
        // The collection of a character map in PDF 1.7 and in PDF 2.0.
        for (Map.Entry<?, ?> e : sorted((Map<?, ?>) get(null, Class.forName(font + "cmap.CharacterCollections"), "map"))) {
            Object[] infos = (Object[]) e.getValue();
            String line = "collection\t" + e.getKey();
            for (int i = 1; i < 3; i++) {
                org.verapdf.pd.font.cmap.CharacterCollections.CIDSystemInfo info = (org.verapdf.pd.font.cmap.CharacterCollections.CIDSystemInfo) infos[i];
                line += "\t" + info.getRegistry().getRegistry() + "\t" + info.getOrdering().getOrdering() + "\t" + info.getSupplement();
            }
            out.add(line);
        }
        try (InputStream in = VeraPdf.class.getResourceAsStream("/font/AdobeGlyphList.txt")) {
            for (String line : new String(in.readAllBytes(), StandardCharsets.ISO_8859_1).split("\r?\n")) out.add("glyph\t" + line);
        }
        write(dir, "fonts.tsv", out);
    }

    static boolean exists(String name) {
        try {
            Class.forName(name);
            return true;
        } catch (ClassNotFoundException e) {
            return false;
        }
    }

    /** The predefined character maps without their comments: for each its name, a length and that many deflated bytes. */
    static void cmaps(String dir) throws Exception {
        java.net.URL where = VeraPdf.class.getResource("/font/cmap/Identity-H");
        TreeMap<String, byte[]> maps = new TreeMap<>();
        try (java.util.jar.JarFile jar = ((java.net.JarURLConnection) where.openConnection()).getJarFile()) {
            for (java.util.jar.JarEntry e : Collections.list(jar.entries())) {
                if (!e.getName().matches("font/cmap/[^/]+")) continue;
                StringBuilder text = new StringBuilder();
                for (String line : new String(jar.getInputStream(e).readAllBytes(), StandardCharsets.ISO_8859_1).split("[\r\n]+"))
                    if (!line.startsWith("%")) text.append(line).append('\n');
                maps.put(e.getName().substring(10), text.toString().getBytes(StandardCharsets.ISO_8859_1));
            }
        }
        try (DataOutputStream out = new DataOutputStream(new FileOutputStream(new File(dir, "cmaps.bin")))) {
            for (Map.Entry<String, byte[]> e : maps.entrySet()) {
                ByteArrayOutputStream packed = new ByteArrayOutputStream();
                try (java.util.zip.DeflaterOutputStream d = new java.util.zip.DeflaterOutputStream(packed, new java.util.zip.Deflater(9))) {
                    d.write(e.getValue());
                }
                out.writeUTF(e.getKey());
                out.writeInt(packed.size());
                packed.writeTo(out);
            }
        }
    }

    static List<Map.Entry<?, ?>> sorted(Map<?, ?> m) {
        List<Map.Entry<?, ?>> l = new ArrayList<>(m.entrySet());
        l.sort(Comparator.comparing(e -> e.getKey().toString()));
        return l;
    }

    /** Java puts the getters into the text of a test, inside its strings too. Nothing here may depend on that. */
    static void check(String type, String test) {
        List<String> names = new ArrayList<>(ModelHelper.getListOfProperties(type));
        for (String l : ModelHelper.getListOfLinks(type)) names.add(l + "_size");
        java.util.regex.Matcher m = Pattern.compile("\"[^\"]*\"|'[^']*'").matcher(test);
        while (m.find())
            for (String w : m.group().split("\\W"))
                if (names.contains(w)) System.err.println("name in a string: " + type + " " + w + " in " + test);
    }
}
