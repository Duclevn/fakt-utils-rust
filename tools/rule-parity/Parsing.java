import com.facturxutils.core.internal.XmlSupport;
import java.io.ByteArrayOutputStream;
import java.nio.charset.*;
import java.nio.file.*;
import java.util.*;

/**
 * What Java's parser takes and refuses, for audit.mjs. Arguments: the folder to write to, and the encodings.tsv
 * whose names to ask for besides those of this JVM.
 * parsing.tsv: case, document (\\XX is a byte), ok or refused, text of the root element.
 * encodings.tsv: name; an ASCII document declaring it, without a byte order mark and after one of UTF-8, UTF-16 LE
 * and UTF-16 BE; and one without a mark that holds the byte E9. The names are the same in lower case.
 */
public class Parsing {
    static final Map<String, byte[]> cases = new LinkedHashMap<>();
    static final Charset L1 = StandardCharsets.ISO_8859_1, U8 = StandardCharsets.UTF_8;
    static final byte[] M8 = {(byte)0xEF,(byte)0xBB,(byte)0xBF}, LE = {(byte)0xFF,(byte)0xFE}, BE = {(byte)0xFE,(byte)0xFF}, NONE = {};

    static byte[] join(byte[]... parts) {
        var out = new ByteArrayOutputStream();
        for (var p : parts) out.writeBytes(p);
        return out.toByteArray();
    }
    static void add(String id, byte[] bytes) {
        if (cases.put(id, bytes) != null) throw new Error("twice: " + id);
    }
    static void text(String group, String... docs) {
        int i = 0;
        for (String d : docs) add(group + "-" + ++i, d.getBytes(U8));
    }
    static String decl(String name) {
        return "<?xml version=\"1.0\" encoding=\"" + name + "\"?>";
    }
    /** "ok" with the root's text, or "refused". */
    static String[] parse(byte[] bytes) {
        try {
            return new String[] {"ok", escape(XmlSupport.parse(bytes).getDocumentElement().getTextContent().getBytes(U8))};
        } catch (com.facturxutils.core.FacturxException e) {
            return new String[] {"refused", "-"};
        }
    }
    static String escape(byte[] bytes) {
        var s = new StringBuilder();
        for (byte b : bytes) {
            if (b >= 0x20 && b < 0x7F && b != '\\') s.append((char) b);
            else s.append(String.format("\\%02X", b & 0xFF));
        }
        return s.toString();
    }

    static void build() {
        String a = "<a>x</a>";
        for (String v : List.of("1.0", "1.1", "1.2", "1.00", "1", "2.0", "", " 1.0", "1.0 ", "1,0")) add("version-" + v.replace(' ', '~'), ("<?xml version=\"" + v + "\"?>" + a).getBytes(U8));
        for (String s : List.of("yes", "no", "true", "false", "maybe", "YES", "", " yes")) add("standalone-" + s.replace(' ', '~'), ("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"" + s + "\"?>" + a).getBytes(U8));
        text("declaration",
            a, "\n" + a, "\n<?xml version=\"1.0\"?>" + a, " <?xml version=\"1.0\"?>" + a, "<!-- c --><?xml version=\"1.0\"?>" + a,
            "<?xml version='1.0' encoding='UTF-8'?>" + a, "<?xml version='1.0' encoding=\"UTF-8\" standalone='no'?>" + a,
            "<?xml version=\"1.0' encoding=\"UTF-8\"?>" + a, "<?xml version=\"1.0\" encoding=\"UTF-8'?>" + a,
            "<?xml version = \"1.0\" encoding = \"UTF-8\" standalone = \"yes\" ?>" + a,
            "<?xml\tversion=\"1.0\"\tencoding=\"UTF-8\"\t?>" + a, "<?xml\r\n version=\"1.0\"\r\n encoding=\"UTF-8\"\r\n?>\r\n" + a, "<?xml\nversion\n=\n\"1.0\"\nencoding\n=\n\"UTF-8\"\n?>\n" + a,
            "<?xml version=\"1.0\"encoding=\"UTF-8\"?>" + a, "<?xml version=\"1.0\" encoding=\"UTF-8\"standalone=\"yes\"?>" + a,
            "<?xml\u00A0version=\"1.0\"?>" + a, "<?xml version=\"1.0\"\u00A0encoding=\"UTF-8\"?>" + a,
            "<?xml encoding=\"UTF-8\"?>" + a, "<?xml encoding=\"UTF-8\" version=\"1.0\"?>" + a, "<?xml version=\"1.0\" standalone=\"yes\" encoding=\"UTF-8\"?>" + a,
            "<?xml standalone=\"yes\"?>" + a, "<?xml version=\"1.0\" standalone=\"yes\"?>" + a, "<?xml?>" + a, "<?xml ?>" + a, "<?xml   ?>" + a,
            "<?xml version=\"1.0\" version=\"1.0\"?>" + a, "<?xml version=\"1.0\" encoding=\"UTF-8\" encoding=\"UTF-8\"?>" + a, "<?xml version=\"1.0\" standalone=\"no\" standalone=\"no\"?>" + a,
            "<?xml version=\"1.0\" other=\"1\"?>" + a, "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"no\" other=\"1\"?>" + a,
            "<?xml Version=\"1.0\"?>" + a, "<?xml version=\"1.0\" Encoding=\"UTF-8\"?>" + a, "<?XML version=\"1.0\"?>" + a, "<?Xml version=\"1.0\"?>" + a,
            "<?xml version=1.0?>" + a, "<?xml version=\"1.0\" encoding=UTF-8?>" + a, "<?xml version=\"1.0\" encoding=?>" + a, "<?xml version=\"1.0\" encoding?>" + a, "<?xml version?>" + a,
            "<?xml version=\"1.0\">" + a, "<?xml version=\"1.0\"? >" + a, "<?xml version=\"1.0\" ??>" + a, "<?xml version=\"1.0\"", "<?xml version=\"1.0\"?>",
            "<?xml version=\"1.0\"?><?xml version=\"1.0\"?>" + a, "<?xml version=\"1.0\"?>" + a + "<?xml version=\"1.0\"?>", "<?xml version=\"1.0\"?><?xml-stylesheet href=\"a.xsl\"?>" + a,
            "<?xml-stylesheet href=\"a.xsl\"?>" + a, "<?xml-stylesheet encoding=\"nowhere\"?>" + a, "<?xmlish encoding=\"nowhere\"?>" + a, "<a>x<!-- <?xml version=\"1.0\" encoding=\"nowhere\"?> --></a>",
            "<?xml version=\"1.0\" encoding=\"UTF-8\" ?><!-- encoding=\"nowhere\" --><a>x</a>", "<?xml version=\"&#49;.0\"?>" + a, "<?xml version=\"1.0\" encoding=\"&#85;TF-8\"?>" + a,
            "<?xml version=\"1.0\"" + " ".repeat(500) + "encoding=\"nowhere\"?>" + a, "<?xml version=\"1.0\"" + " ".repeat(500) + "encoding=\"UTF-8\"?>" + a,
            "", " ", "x", "<", "<a", "<a>", "</a>");
        // Encodings against byte order marks and against what the bytes are.
        String[] names = {null, "UTF-8", "utf-8", "UTF-16", "utf-16", "Utf-16", "UTF-16LE", "utf-16le", "UTF-16BE", "ISO-10646-UCS-2", "ISO-10646-UCS-4", "UTF-32", "UTF-7", "UTF8", "UTF16", "unicode",
            "ISO-8859-1", "US-ASCII", "ANSI", "windows-1252", "IBM037", "nowhere", "", " UTF-8", "UTF-8 ", "8859-1", "UTF_8", "UTF 8"};
        for (String n : names) {
            String id = n == null ? "none" : n.isEmpty() ? "empty" : n.replace(' ', '~');
            String d = (n == null ? "<?xml version=\"1.0\"?>" : decl(n)) + a, w = d.replace("x</a>", "\u00E9\u20AC</a>");
            add("plain-" + id, d.getBytes(U8));
            add("mark8-" + id, join(M8, d.getBytes(U8)));
            add("mark8-wide-" + id, join(M8, w.getBytes(U8)));
            add("le-mark-" + id, join(LE, d.getBytes(StandardCharsets.UTF_16LE)));
            add("be-mark-" + id, join(BE, w.getBytes(StandardCharsets.UTF_16BE)));
            add("le-mark-8bit-" + id, join(LE, d.getBytes(U8)));
        }
        byte[] le = (decl("UTF-16") + a).getBytes(StandardCharsets.UTF_16LE), be = (decl("UTF-16") + a).getBytes(StandardCharsets.UTF_16BE);
        add("marks-8-8", join(M8, M8, a.getBytes(U8)));
        add("marks-8-8-declared", join(M8, M8, decl("UTF-8").getBytes(U8), a.getBytes(U8)));
        add("marks-le-le", join(LE, LE, le));
        add("marks-be-be", join(BE, BE, be));
        add("marks-le-be", join(LE, be));
        add("mark-in-text", ("<a>\uFEFFx</a>").getBytes(U8));
        add("mark-after-root", ("<a>x</a>\uFEFF").getBytes(U8));
        add("mark-only", M8);
        add("odd-le", join(LE, le, new byte[] {0x20}));
        add("odd-le-newline", join(LE, le, new byte[] {0x0A}));
        add("odd-le-zero", join(LE, le, new byte[] {0}));
        add("odd-be", join(BE, be, new byte[] {0}));
        add("cut-le", join(LE, Arrays.copyOf(le, le.length - 1)));
        add("space-le", join(LE, le, new byte[] {0x20, 0}));
        add("half-pair-le", join(LE, "<a>".getBytes(StandardCharsets.UTF_16LE), new byte[] {0x3D, (byte)0xD8}, "</a>".getBytes(StandardCharsets.UTF_16LE)));
        add("low-first-le", join(LE, "<a>".getBytes(StandardCharsets.UTF_16LE), new byte[] {0, (byte)0xDE}, "</a>".getBytes(StandardCharsets.UTF_16LE)));
        add("pair-le", join(LE, "<a>\uD83D\uDE00</a>".getBytes(StandardCharsets.UTF_16LE)));
        // Bytes that are not the encoding's.
        String[] bad = {"E9", "C3", "C3 28", "C0 80", "ED A0 80", "F4 90 80 80", "F0 9F 98 80", "EF BF BE", "EF BF BF", "C2 85", "7F", "C2 80", "81", "80", "FF"};
        for (String n : new String[] {null, "UTF-8", "US-ASCII", "ASCII", "ISO-8859-1", "windows-1252"}) for (String b : bad)
            add("bytes-" + (n == null ? "none" : n) + "-" + b.replace(" ", ""), join((n == null ? "" : decl(n)).getBytes(U8), "<a>".getBytes(U8), HexFormat.of().parseHex(b.replace(" ", "")), "</a>".getBytes(U8)));
        text("namespace",
            "<a xmlns:p=\"\"/>", "<p:a xmlns:p=\"\"/>", "<a xmlns=\"\"/>", "<a xmlns:p=\"u\"><b xmlns:p=\"\"/></a>", "<a xmlns:p=''/>", "<a xmlns:p=\" \"/>", "<a><b><c xmlns:p = \"\"/></b></a>",
            "<?xml version=\"1.1\"?><a xmlns:p=\"\"/>", "<?xml version=\"1.1\"?><p:a xmlns:p=\"\"/>", "<?xml version=\"1.1\"?><p:a xmlns:p=\"u\"><b xmlns:p=\"\"/></p:a>", "<?xml version=\"1.1\"?><p:a xmlns:p=\"u\"><p:b xmlns:p=\"\"/></p:a>",
            "<a xmlns:xmlns=\"u\"/>", "<a xmlns:xmlns=\"http://www.w3.org/2000/xmlns/\"/>", "<a xmlns:p=\"http://www.w3.org/2000/xmlns/\"/>", "<a xmlns=\"http://www.w3.org/2000/xmlns/\"/>",
            "<a xmlns:xml=\"u\"/>", "<a xmlns:xml=\"http://www.w3.org/XML/1998/namespace\"/>", "<a xmlns:p=\"http://www.w3.org/XML/1998/namespace\"/>", "<a xmlns=\"http://www.w3.org/XML/1998/namespace\"/>",
            "<p:a/>", "<a p:b=\"1\"/>", "<xml:a/>", "<xmlns:a/>", "<xmlns/>", "<a xmlns:p=\"u\" xmlns:p=\"u\"/>", "<a xmlns=\"u\" xmlns=\"u\"/>", "<a xmlns:p=\"u\" xmlns:q=\"u\" p:b=\"1\" q:b=\"2\"/>",
            "<a xmlns:p=\"u\" p:b=\"1\" b=\"2\"/>", "<a b=\"1\" b=\"1\"/>", "<a xmlns:p=\"u v\"/>", "<a xmlns:p=\"%zz\"/>", "<a xmlns:xmlfoo=\"u\"/>", "<a xmlns:XML=\"u\"/>", "<a xmlns:=\"u\"/>",
            "<a:b:c xmlns:a=\"u\"/>", "<:a/>", "<a:/>", "<a xmlns:p=\"u\" p:q:r=\"1\"/>", "<a :b=\"1\"/>", "<a b:=\"1\"/>", "<a xmlns:p=\"u\"><p:b></p:b></a>", "<a xmlns:p=\"u\" xmlns:q=\"u\"><p:b></q:b></a>",
            "<a xmlns:p=\"u\"><b xmlns:p=\"v\"/><p:c/></a>", "<a><b xmlns:p=\"v\"/><p:c/></a>", "<a><!-- xmlns:p=\"\" --></a>", "<a><![CDATA[<b xmlns:p=\"\"/>]]></a>", "<a b=\" xmlns:p=''\"/>", "<a>xmlns:p=\"\"</a>");
        text("markup",
            "<a>]]></a>", "<a>]]&gt;</a>", "<a b=\"]]>\"/>", "<a><![CDATA[x]]]]></a>", "<a><![CDATA[x</a>", "<a><![cdata[x]]></a>", "<![CDATA[x]]><a/>", "<a/><![CDATA[x]]>",
            "<a><!-- a -- b --></a>", "<a><!-- a ---></a>", "<a><!----></a>", "<a><!-- a </a>", "<a><!--->--></a>", "<a/><!-- c -->", "<a/><!-- c --> \n<?p?>\n",
            "<a><?p?></a>", "<a><?p x?></a>", "<a><? p?></a>", "<a><?xml x?></a>", "<a><?XmL x?></a>", "<a><?p:q x?></a>", "<a><?p x></a>", "<a><?1?></a>", "<a><??></a>", "<a><?p+?></a>",
            "<a b=1/>", "<a b/>", "<a b=\"<\"/>", "<a b=\"&lt;\"/>", "<a b=\"1\"c=\"2\"/>", "<a b=\"1'/>", "<a b = \"1\"/>", "<a b='\"'/>", "<a b=\">\"/>", "<a / >", "< a/>", "<a></a >", "<a></ a>", "<a></a b=\"1\">", "<a></b>", "<a><b></a></b>", "<A></a>",
            "<a/>x", "x<a/>", "<a/><b/>", "<a/>&#32;", "<a/>\u00A0", "\u00A0<a/>", "<a/>\n\t \r\n", "<a>&amp;&lt;&gt;&quot;&apos;</a>", "<a>&nbsp;</a>", "<a>&foo;</a>", "<a>&</a>", "<a>& </a>", "<a>&amp</a>", "<a b=\"&\"/>", "<a b=\"&foo;\"/>",
            "<a>&#65;&#x41;</a>", "<a>&#X41;</a>", "<a>&#0;</a>", "<a>&#1;</a>", "<a>&#9;&#10;&#13;</a>", "<a>&#x1F;</a>", "<a>&#x7F;&#x85;</a>", "<a>&#xD800;</a>", "<a>&#xFFFE;</a>", "<a>&#xFFFF;</a>", "<a>&#x10FFFF;</a>", "<a>&#x110000;</a>", "<a>&#x100000041;</a>", "<a>&#4294967361;</a>", "<a>&#;</a>", "<a>&#x;</a>", "<a>&# 65;</a>", "<a>&#65 </a>", "<a>&#00065;</a>", "<a b=\"&#1;\"/>", "<a b=\"&#xFFFE;\"/>",
            "<a>\u0001</a>", "<a>\u0000</a>", "<a>\u001F</a>", "<a>\u007F</a>", "<a>\u0085</a>", "<a>\u2028</a>", "<a>\uFFFE</a>", "<a>\uFFFF</a>", "<a>\uFFFD</a>", "<a b=\"\u0001\"/>", "<a b=\"\uFFFE\"/>", "<a><!-- \u0001 --></a>", "<a><!-- \uFFFE --></a>", "<a><?p \u0001?></a>", "<a><![CDATA[\u0001]]></a>", "<a><![CDATA[\uFFFE]]></a>", "<a\u000B/>", "<a\u00A0b=\"1\"/>", "<a>x\r\ny\rz</a>",
            "<!DOCTYPE a><a/>", "<!DOCTYPE a [<!ENTITY e \"x\">]><a>&e;</a>", "<!doctype a><a/>", "<a><!DOCTYPE a></a>", "<!ELEMENT a ANY><a/>",
            "<a xml:space=\"bad\"/>", "<a xml:space=\"preserve\"/>", "<a xml:lang=\"\"/>", "<a xml:lang=\"??\"/>", "<a xml:id=\"1\"/>", "<a xml:other=\"1\"/>",
            "<1a/>", "<-a/>", "<.a/>", "<_a/>", "<a.b-c_1/>", "<a+/>", "<\u00E9/>", "<a\u00B7/>", "<\u00B7a/>", "<a\u00D7/>", "<\u4E2D/>", "<a\u0300/>", "<\u0300a/>", "<a\u2070/>", "<\uD800\uDC00/>", "<a\uD83D\uDE00/>", "<a \u00E9=\"1\"/>");
        text("one-one",
            "<?xml version=\"1.1\"?><a>\u0080</a>", "<?xml version=\"1.1\"?><a>\u007F</a>", "<?xml version=\"1.1\"?><a>\u0085</a>", "<?xml version=\"1.1\"?><a>\u009F</a>", "<?xml version=\"1.1\"?><a>\u00A0</a>", "<?xml version=\"1.1\"?><a b=\"\u0086\"/>", "<?xml version=\"1.1\"?><a><!-- \u0086 --></a>", "<?xml version=\"1.1\"?><a><![CDATA[\u0086]]></a>", "<?xml version=\"1.1\"?><a><?p \u0086?></a>",
            "<?xml version=\"1.1\"?><a>&#1;</a>", "<?xml version=\"1.1\"?><a>&#x86;</a>", "<?xml version=\"1.1\"?><a>&#0;</a>", "<?xml version=\"1.1\"?><a>\u0001</a>", "<?xml version=\"1.1\"?><a>\u2028</a>", "<?xml version=\"1.1\"?>\u0085<a>x</a>", "<?xml version=\"1.1\"?>\u2028<a\u0085b=\"1\">x</a>", "<?xml version=\"1.1\"\u0085?><a>x</a>", "<?xml version=\"1.1\" encoding=\"UTF-8\"?><a>\u00E9</a>", "<?xml version='1.1'?><a>x</a>", "<?xml version = \"1.1\" ?><a>x</a>", "<?xml  version=\"1.1\"?><a>x</a>", "<?xml version=\"1.1\"?>\r\n<a>x\r\ny</a>", "<?xml version=\"1.1\"?><a\u00D7/>", "<?xml version=\"1.1\"?><a\u2070/>", "<?xml version=\"1.1\"?><\uD800\uDC00/>");
        add("one-one-latin1", join("<?xml version=\"1.1\" encoding=\"ISO-8859-1\"?><a>".getBytes(L1), new byte[] {(byte)0x86}, "</a>".getBytes(L1)));
        add("one-one-cp1252", join("<?xml version=\"1.1\" encoding=\"windows-1252\"?><a>".getBytes(L1), new byte[] {(byte)0x86}, "</a>".getBytes(L1)));
        // Bytes of UTF-16 without a mark; those of other tables; lengths; and what only looks like a declaration.
        for (String n : new String[] {null, "UTF-8", "UTF-16", "UTF-16LE", "UTF-16BE"}) for (boolean little : new boolean[] {true, false}) {
            Charset c = little ? StandardCharsets.UTF_16LE : StandardCharsets.UTF_16BE;
            add((little ? "le" : "be") + "-plain-" + n, ((n == null ? "<?xml version=\"1.0\"?>" : decl(n)) + "<a>\u00E9\u20AC</a>").getBytes(c));
        }
        add("le-plain-undeclared", "<a>x</a>".getBytes(StandardCharsets.UTF_16LE));
        add("be-plain-undeclared", "<a>x</a>".getBytes(StandardCharsets.UTF_16BE));
        add("le-plain-instruction", "<?p?><a>x</a>".getBytes(StandardCharsets.UTF_16LE));
        add("le-plain-odd", join(le, new byte[] {0x20}));
        for (String n : List.of("IBM850", "ISO-8859-15", "IBM-1252", "CP5348", "CESU-8", "KOI8-R", "MACROMAN", "UNICODE-1-1-UTF-8")) {
            add("table-" + n, join(decl(n).getBytes(U8), "<a>".getBytes(U8), "\u00E9".getBytes(Charset.forName(n)), "</a>".getBytes(U8)));
            add("table-ascii-" + n, (decl(n) + a).getBytes(U8));
        }
        for (String s : List.of("<?xml-stylesheet encoding=\"ISO-8859-1\"?>", "<?xmlish encoding='ISO-8859-1'?>", "<?xml-stylesheet href=\"encoding.xsl\" type=\"text/xsl\"?>", "<?xml version=\"1.0\" standalone='yes'?><?p encoding='ISO-8859-1'?>")) {
            add("instruction-latin1-" + s.length(), join(s.getBytes(U8), "<a>".getBytes(U8), new byte[] {(byte)0xE9}, "</a>".getBytes(U8)));
            add("instruction-utf8-" + s.length(), (s + "<a>\u00E9</a>").getBytes(U8));
        }
        for (int n : new int[] {500, 999, 1000, 1001}) {
            String s = "n".repeat(n), p = "p".repeat(500), u = "\u00E9".repeat(n);
            text("length-" + n, "<" + s + "/>", "<a " + s + "=\"1\"/>", "<a xmlns:" + s + "=\"u\"/>", "<a xmlns=\"" + s + "\"/>", "<a xmlns:p=\"" + s + "\"/>", "<?" + s + "?><a/>", "<a><?" + s + " x?></a>",
                "<" + p + ":" + s + " xmlns:" + p + "=\"u\"/>", "<a xmlns:" + p + "=\"u\" " + p + ":" + s + "=\"1\"/>", "<" + u + "/>", "<a xmlns=\"" + u + "\"/>", "<a b=\"" + s + "\"/>", "<a xmlns:p=\"" + "&#110;".repeat(n) + "\"/>",
                "<a>&" + s + ";</a>", "<a b=\" xmlns:p='" + s + "'\"/>", "<a><![CDATA[<" + s + "/>]]></a>");
        }
        for (int n : new int[] {199, 200, 201, 202, 10001}) {
            var s = new StringBuilder("<a");
            for (int i = 0; i < n; i++) s.append(" b").append(i).append("=\"1\"");
            add("attributes-" + n, (s + "/>").getBytes(U8));
            s = new StringBuilder("<a");
            for (int i = 0; i < n; i++) s.append(" xmlns:b").append(i).append("=\"u\"");
            add("namespaces-" + n, (s + "/>").getBytes(U8));
        }
        text("double", "<a xmlns:xml=\"http://www.w3.org/XML/1998/namespace\" xmlns:xml=\"http://www.w3.org/XML/1998/namespace\"/>", "<a xmlns:xml=\"http://www.w3.org/XML/1998/namespace\"><b xmlns:xml=\"http://www.w3.org/XML/1998/namespace\"/></a>",
            "<a xml:lang=\"a\" xml:lang=\"b\"/>", "<a xmlns:xml = 'http://www.w3.org/XML/1998/namespace' b=\"1\" xmlns:xml\n=\"http://www.w3.org/XML/1998/namespace\"/>", "<a xmlns:p=\"\" xmlns:p=\"u\"/>", "<a xmlns=\"\" xmlns=\"\"/>",
            "<a b=\" xmlns:xml='' xmlns:xml=''\"/>");
        text("entities", "<a>" + "&amp;".repeat(3000) + "</a>", "<a>" + "&#65;".repeat(3000) + "</a>", "<a b=\"" + "&lt;".repeat(3000) + "\"/>", "<a>" + "&amp;".repeat(120000) + "</a>");
    }

    public static void main(String[] args) throws Exception {
        Path dir = Path.of(args[0]);
        build();
        var out = new StringBuilder();
        cases.forEach((id, bytes) -> out.append(id).append('\t').append(escape(bytes)).append('\t').append(String.join("\t", parse(bytes))).append('\n'));
        Files.writeString(dir.resolve("parsing.tsv"), out);
        // Every name this JVM or its parser knows, and names the web's tables know.
        var names = new TreeSet<String>();
        Charset.availableCharsets().forEach((n, c) -> { names.add(n.toUpperCase(Locale.ROOT)); for (String s : c.aliases()) names.add(s.toUpperCase(Locale.ROOT)); });
        var map = Class.forName("com.sun.org.apache.xerces.internal.util.EncodingMap").getDeclaredField("fIANA2JavaMap");
        map.setAccessible(true);
        for (Object k : ((Map<?, ?>) map.get(null)).keySet()) names.add(k.toString());
        for (String row : Files.readAllLines(Path.of(args[1]))) names.add(row.split("\t")[0]);
        var table = new StringBuilder();
        for (String n : names) {
            var row = new StringJoiner("\t").add(n);
            String d = decl(n) + "<a>x</a>";
            for (byte[] mark : new byte[][] {NONE, M8, LE, BE}) {
                Charset c = mark == LE ? StandardCharsets.UTF_16LE : mark == BE ? StandardCharsets.UTF_16BE : U8;
                String upper = String.join(" ", parse(join(mark, d.getBytes(c)))), lower = String.join(" ", parse(join(mark, d.replace(n, n.toLowerCase(Locale.ROOT)).getBytes(c))));
                if (!upper.equals(lower)) throw new Error(n + ": " + upper + ", " + lower);
                row.add(upper.equals("ok x") ? "ok" : upper.startsWith("ok") ? upper : "refused");
            }
            row.add(parse(join(d.replace("x</a>", "").getBytes(U8), new byte[] {(byte)0xE9}, "</a>".getBytes(U8)))[0]);
            table.append(row).append('\n');
        }
        Files.writeString(dir.resolve("encodings.tsv"), table);
    }
}
