import java.io.StringReader;
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import java.util.*;
import javax.xml.XMLConstants;
import javax.xml.transform.stream.StreamSource;
import javax.xml.validation.*;

/**
 * What the JDK's schema validator, which phive runs, takes as a value of each built-in type, for audit.mjs.
 * Argument: the folder to write to. datatypes.tsv: value (\XX is a byte), the types that take it.
 * schemas.tsv: case, schema, document, and whether it is valid; the cases named words-… have what is said of it.
 */
public class Schemas {
    static final List<String> TYPES = List.of("string", "normalizedString", "token", "language", "Name", "NCName", "ID", "IDREF", "IDREFS", "ENTITY", "NMTOKEN", "NMTOKENS", "QName",
        "anyURI", "boolean", "decimal", "integer", "nonNegativeInteger", "positiveInteger", "nonPositiveInteger", "negativeInteger", "long", "int", "short", "byte", "unsignedLong", "unsignedInt",
        "unsignedShort", "unsignedByte", "double", "float", "date", "time", "dateTime", "duration", "gYear", "gYearMonth", "gMonth", "gMonthDay", "gDay", "base64Binary", "hexBinary");
    static final Set<String> values = new LinkedHashSet<>();
    static final StringBuilder schemas = new StringBuilder();

    static void add(String... all) { values.addAll(List.of(all)); }

    static String verdict(String id, String schema, String xml) throws Exception {
        Validator v = SchemaFactory.newInstance(XMLConstants.W3C_XML_SCHEMA_NS_URI).newSchema(new StreamSource(new StringReader(schema))).newValidator();
        List<String> errors = errors(v, xml);
        return errors.isEmpty() ? "valid" : id.startsWith("words") ? escape(String.join("\n", errors)) : "invalid";
    }
    static boolean valid(Validator v, String xml) throws Exception { return errors(v, xml).isEmpty(); }
    static List<String> errors(Validator v, String xml) throws Exception {
        List<String> errors = new ArrayList<>();
        v.setErrorHandler(new org.xml.sax.ErrorHandler() {
            public void warning(org.xml.sax.SAXParseException e) { }
            public void error(org.xml.sax.SAXParseException e) { errors.add(e.getMessage()); if (System.getenv("SHOW") != null) System.err.println("  " + e.getMessage()); }
            public void fatalError(org.xml.sax.SAXParseException e) { throw new RuntimeException(e.getMessage() + "\n" + xml); }
        });
        // As phive does: a tree, and not the text.
        var f = javax.xml.parsers.DocumentBuilderFactory.newInstance();
        f.setNamespaceAware(true);
        v.validate(new javax.xml.transform.dom.DOMSource(f.newDocumentBuilder().parse(new org.xml.sax.InputSource(new StringReader(xml)))));
        return errors;
    }
    static String quote(String s) {
        var out = new StringBuilder();
        s.codePoints().forEach(c -> { if (c < 0x20 && c != ' ' || c == '&' || c == '<' || c == '>' || c == '"') out.append("&#").append(c).append(';'); else out.appendCodePoint(c); });
        return out.toString();
    }
    static String escape(String s) {
        var out = new StringBuilder();
        for (byte b : s.getBytes(StandardCharsets.UTF_8)) out.append(b >= 0x20 && b < 0x7F && b != '\\' ? String.valueOf((char) b) : String.format("\\%02X", b & 0xFF));
        return out.toString();
    }

    static void values() {
        add("", " ", "\t", "a", "A", " a ", "a b", "a  b", "a\nb", "\ta", "a\u00A0", "\u2003a", "-", ".", ":", "_", "a:b", "a:b:c", ":a", "a:", "x:a", "xs:a", "xml:a", "xmlns:a", "1a", "-a", ".a", "a-1.b_c", "a+", "a/b",
            "\u00E9", "x\u00B2", "x\u00B7", "\u00B7x", "x\u0387", "x\u00BD", "\u4E2D", "\u3007", "x\u0660", "x\u0300", "\u0300x", "x\u203F", "\u00AA", "\u00B5", "\u0132", "\u0133", "\u01C4", "\u0221", "\u037B", "\u1E9E", "\uFF21", "\uD835\uDC00", "\uD83D\uDE00", "x\uD83D\uDE00", "\u200C", "\u212A", "\u0370", "a \u00E9 b");
        add("en", "en-GB", "EN-gb", "abcdefgh", "abcdefghi", "en-", "-en", "en--GB", "en-12345678", "en-123456789", "e1", "1", "en_GB", "x-a", "\u00E9n", "i-klingon", "en GB");
        add("true", "false", "TRUE", "True", "0", "01", " true ", "yes", "no", "tr ue");
        add("+1", "-1", "+0", "-0", "00", "007", "+-1", "--1", "- 1", "+", "1.", ".5", "1.0", "-.5", "+.5", "-.", "+.", "1..0", "1.0.0", "1,0", "1 000", "1e5", "1E5", "1e+5", "1e-5", "1e", "e5", "1e5.0", "1e 5", ".e1", "1.e1", ".1e1", "+1e1", "-1E-1", "1E400", "1E-400", "3.5E38", "1e+", "1e--5", "\u0661", "\uFF11", "\u06F1.5", "0x1", "0x1p3", "1d", "1f", "1D", "1F", "1L", "INF", "+INF", "-INF", "NaN", "-NaN", "inf", "nan", "Infinity", "-Infinity", "1_000",
            "127", "128", "-128", "-129", "255", "256", "32767", "32768", "-32768", "-32769", "65535", "65536", "2147483647", "2147483648", "-2147483648", "-2147483649", "4294967295", "4294967296", "9223372036854775807", "9223372036854775808", "-9223372036854775808", "-9223372036854775809", "18446744073709551615", "18446744073709551616", "+18446744073709551615",
            "170141183460469231731687303715884105728", "-170141183460469231731687303715884105729", "0000000000000000000000000000000000000000000000000001", "-0000", "+0000", "1234567890".repeat(30), "0." + "1".repeat(300), "1".repeat(300) + ".0");
        String[] days = {"2026-01-02", "2026-12-31", "2026-13-01", "2026-00-01", "2026-01-00", "2026-01-32", "2026-02-28", "2026-02-29", "2024-02-29", "2024-02-30", "2100-02-29", "2000-02-29", "1900-02-29", "2026-04-31", "2026-06-31", "2026-1-2", "2026-01-2", "2026-1-02", "26-01-02", "026-01-02", "0026-01-02", "02026-01-02", "12026-01-02", "0000-01-01", "-0000-01-01", "-0001-01-01", "-2026-01-02", "-0004-02-29", "-0001-02-29", "--2026-01-02", "+2026-01-02",
            "2147483647-06-22", "2147483648-06-22", "-2147483648-06-22", "-2147483649-06-22", "99999999999-01-01", "20260102", "2026/01/02", "2026-01-02-", "2026-01--2", "2026-01-", "2026-01", "2026-13", "2026-1", "2026-00", "202-01", "02026-01", "12026-01", "-2026-01", "0000-01", "2026", "02026", "12026", "202", "-2026", "0000", "-0000", "2147483647", "20\u066626-01-02", "2026-01-0a", "2026-01-0x", "20a6-01-02", "0x7E-01-02", " 2026-01-02 ", "2026-01-02 ", "2026 -01-02", "2026-01-02\n", "02-01-2026"};
        String[] zones = {"", "Z", "z", "+01:00", "-01:00", "+14:00", "-14:00", "+14:01", "+13:59", "+15:00", "+00:00", "-00:00", "+1:00", "+01:0", "+0100", "+01", "01:00", " Z", " +01:00", "Z+01:00", "ZZ", "+01:60", "+01:59", "+-1:00", "+0a:00", "+01:00Z", "+01:00:00", "+24:00", "GMT", "\u22121:00", "+01-00", "+01:00 "};
        String[] times = {"10:20:30", "24:00:00", "24:00:00.0", "24:00:00.1", "24:00:01", "24:01:00", "25:00:00", "23:59:59", "23:59:60", "23:60:00", "00:00:00", "10:20", "10", "1:20:30", "10:2:30", "10:20:3", "10:20:30.", "10:20:30.5", "10:20:30.123456789012", "10:20:30,5", "10:20:30.5a", "10:20:30.-5", "10:20:.5", "10-20-30", "10:20:30:40", " 10:20:30", "10: 20:30", "+1:20:30", "10:+2:30", "10:20:+3", "-1:20:30", "\u0661\u0660:20:30", "10:20:30.5.5", "10:20:300", "010:20:30"};
        for (String d : days) add(d, d + "Z", d + "+01:00", d + "T10:20:30");
        for (String z : zones) add("2026-01-02" + z, "10:20:30" + z, "10:20:30.5" + z, "2026-01-02T10:20:30" + z, "2026" + z, "2026-01" + z, "--01" + z, "--01-02" + z, "---02" + z);
        for (String t : times) add(t, "2026-01-02T" + t);
        add("2026-01-02T", "T10:20:30", "2026-01-02t10:20:30", "2026-01-02 10:20:30", "2026-01-02TT10:20:30", "2026-12-31T24:00:00", "2147483647-12-31T24:00:00", "2026-02-30T10:20:30", "2026-01-02T10:20:30T", "2026-01T10:20:30", "2026T10:20:30");
        add("--01", "--12", "--13", "--00", "--1", "--01--", "--12--", "--01--Z", "--13--", "-01", "---01", "---31", "---32", "---00", "---1", "----01", "--02-29", "--02-30", "--02-28", "--04-31", "--12-31", "--12-32", "--1-1", "--01-1", "--01-00", "--00-01", "--13-01", "---", "--", "--aa", "---aa", "--01-aa", "--+1", "---+1", "--01-+1", "--01x", "---01x", "--01-02x");
        add("P1Y", "P1M", "P1D", "PT1H", "PT1M", "PT1S", "P1Y2M3DT4H5M6S", "P1Y2M3DT4H5M6.7S", "-P1Y", "+P1Y", "P", "PT", "P1YT", "P-1Y", "P1.5Y", "P1.5D", "PT1.5H", "PT1.S", "PT.5S", "PT0.5S", "PT1.5.5S", "P1M1Y", "P1D1M", "PT1S1M", "PT1M1H", "P1Y1Y", "PT1H1H", "P1H", "P1S", "PT1Y", "PT1D", "1Y", "P1", "PT1", "P 1Y", "P1Y ", "P1y", "p1Y", "pT1S", "P1Yt1S", "PT1s", "P1W", "P1Y1W", "P0Y", "-P0Y", "P0000000001Y", "P2147483647Y", "P2147483648Y", "P99999999999D", "PT99999999999S", "--P1Y", "-P", "-PT", "P1YT1S", "P1Y1M1DT", "P1YM", "PY", "PTS", "P+1Y", "P1Y-1M", "P1DT1H1M1S1", "PT1M1.S", "P\u0661Y");
        add("YQ==", "YWI=", "YWJj", "YR==", "YWJ=", "Yf==", "YWK=", "YWI", "YQ", "YQ=", "Y===", "====", "=", "Y Q = =", "YQ= =", "Y W J j", "YW Jj", " YWJj ", "YWJj\n", "YW\nJj", "YW\tJj", "YWJjYQ==", "YQ==YWJj", "YWJj====", "YW-_", "YW+/", "YW\u00E9j", "YWJjY", "Y\u00A0WJj", "YWJ\\", "YQ==\n", "  YQ==  ", "AA==", "AAA=", "AAAA", "AB==", "AAB=", "AQ==", "AAE=", "A", "AA", "AAA", "YQ=a");
        add("0F", "0f", "0FB", "0FB7", "0G", "0F B7", "abcdef", "ABCDEF0123", " 0F ", "0\uFF26", "0F\n", "FFF", "g0");
        add("http://example.com", "http://example.com/", "http://example.com/a?b=c#d", "http://", "http:///", "http:////", "http:", "http:#a", "http:a", "http:/a", "http:?a", "1:abc", "+a:b", "a+b:c", "a.b:c", "a-b:c", "a_b:c", "\u00E9:b", "a%20:b", ":a/b", "a/b:c", "?a:b", "#a:b", "#", "?", "?#", "#a#b", "a#b#c", "a?b?c", "?a[b]", "#a[b]", "a[b]", "x:a[b]", "x:/a[b]", "/a[b]", "/a", "//", "///", "//a", "//a/b", "//a:80", "//a:b", "//a:99999", "//a:-1", "//a@b", "//a@b@c", "//@", "//a b", "//a%20b", "//a%2", "http://[bad", "http://[::1]", "http://[::1]/a", "http://[::1]:80", "http://[::1]:", "http://[::1]:x", "http://[::1]:70000", "http://[::1]:+80", "http://[::1]:-1", "http://[::1]:-2", "http://[::1]x", "http://u@[::1]/", "http://u p@[::1]/", "http://u[@[::1]/", "http://u@v@[::1]/",
            "http://[1:2:3:4:5:6:7:8]", "http://[1:2:3:4:5:6:7]", "http://[1:2:3:4:5:6:7:8:9]", "http://[1::8]", "http://[1:2:3:4:5:6:7::]", "http://[1:2:3:4:5:6:7::8]", "http://[::]", "http://[]", "http://[:1]", "http://[1:]", "http://[1::2::3]", "http://[::12345]", "http://[::g]", "http://[::1.2.3.4]", "http://[1:2:3:4:5:6:1.2.3.4]", "http://[1:2:3:4:5:1.2.3.4]", "http://[::1.2.3]", "http://[::1.2.3.256]", "http://[1::1.2.3.4]", "http://[::ffff:1.2.3.4]", "http://[::1:1.2.3.4]", "http://[1.2.3.4]", "http://[::%31]", "http://[::1]?a#b", "http://[::1]#", "http://[ ::1]",
            "http://256.1.1.1", "http://a..b", "http://-a", "http://a_b", "http://a:b:c", "http://a;b", "http://a!b", "%", "%4", "%41", "%4g", "%%41", "a%", "a?%", "a#%", "a?%41", "a?b#%4", "100%", "100% a", "a b", "<a>", "a\\b", "C:\\a", "C:/a", "C:a", "a|b", "a^b", "a`b", "{a}", "a~b", "a!b*c'd(e)", "a;b", "a&b", "a=b", "a$b", "a,b", "a@b", "mailto:a@b", "mailto:", "urn:a:b", "urn:", "urn", "URN:a:b", "urn:a:b#c", "urn:a:b?c", "urn:\u00E9", "\u00E9/\u4E2D\uD83D\uDE00", "a\u007F", "a\u0085", "http://\u00E9.com", "http://\u00E9.com:80", "http://a.com:80\u00E9/", "http://exa mple.com", "http://a\"b", "http://a/[", "http://a?[", "http://a#[", "0088:1234567890", "iso6523-actorid-upis::0088:123", "data:,a", "javascript:a", "//[::1]", "[::1]", "/:", "./:", "a:/", "a://", "a://b", "a:////b", "a: b", " a:b", "tel:+44", "file:///C:/a", "file:///C:\\a", "file://C:\\a", "\\\\a\\b", "../a:b", "*:a", "a:*", "?:", "#:", "a:?", "a:??", "a:?#");
    }

    static void schema(String id, String body, String... documents) throws Exception {
        String schema = "<xs:schema xmlns:xs='http://www.w3.org/2001/XMLSchema' xmlns:t='urn:t' targetNamespace='urn:t' elementFormDefault='qualified'>" + body + "</xs:schema>";
        int i = 0;
        for (String d : documents) {
            String xml = d.replaceFirst("(/?>)", " xmlns='urn:t' xmlns:t='urn:t' xmlns:z='urn:z' xmlns:xs='http://www.w3.org/2001/XMLSchema' xmlns:xsi='http://www.w3.org/2001/XMLSchema-instance'$1");
            if (System.getenv("SHOW") != null) System.err.println(id + " " + d);
            schemas.append(id).append('-').append(++i).append('\t').append(escape(schema)).append('\t').append(escape(xml)).append('\t').append(verdict(id, schema, xml)).append('\n');
        }
    }

    static void schemas() throws Exception {
        for (String process : List.of("lax", "strict", "skip")) {
            String any = "<xs:element name='d' type='xs:date'/><xs:attribute name='g' type='xs:int'/><xs:complexType name='c'><xs:sequence><xs:element name='n' type='xs:int'/></xs:sequence></xs:complexType>"
                + "<xs:element name='r'><xs:complexType><xs:sequence><xs:any processContents='" + process + "' minOccurs='0' maxOccurs='unbounded'/></xs:sequence><xs:anyAttribute processContents='" + process + "'/></xs:complexType></xs:element>";
            schema("any-" + process, any, "<r><d>2026-01-02</d></r>", "<r><d>bad</d></r>", "<r><u/></r>", "<r><u><d>bad</d></u></r>", "<r><z:u><z:v><d>bad</d></z:v><d>2026-01-02</d></z:u></r>", "<r><z:u a='1'>text<d/></z:u></r>",
                "<r><z:u xsi:type='xs:decimal'>abc</z:u></r>", "<r><z:u xsi:type='xs:decimal'>1.5</z:u></r>", "<r><z:u xsi:type='t:c'><n>1</n></z:u></r>", "<r><z:u xsi:type='t:c'><n>x</n></z:u></r>", "<r><z:u xsi:type='t:c'/></r>", "<r><z:u xsi:type='t:none'/></r>", "<r><z:u xsi:type='z:none'/></r>", "<r><z:u xsi:type='q:none'/></r>", "<r><z:u xsi:type=''/></r>", "<r><z:u xsi:type='xs:decimal' a='1'>1</z:u></r>",
                "<r><z:u xsi:nil='true'/></r>", "<r><z:u xsi:nil='bad'/></r>", "<r><z:u xsi:other='1'/></r>", "<r><z:u xsi:schemaLocation='a'/></r>", "<r><z:u xsi:schemaLocation='http://[bad x'/></r>", "<r><z:u xsi:type='xs:decimal' xsi:nil='true'/></r>", "<r><z:u xsi:type='xs:decimal' xsi:nil='false'>1</z:u></r>", "<r><z:u xsi:type='xs:anyType'><d>bad</d></z:u></r>", "<r><z:u xsi:type='xs:anySimpleType'>x</z:u></r>",
                "<r><z:u t:g='bad'/></r>", "<r><z:u t:g='1'/></r>", "<r><z:u t:h='1'/></r>", "<r><z:u><z:v t:g='bad'/></z:u></r>", "<r t:g='bad'/>", "<r t:g='1'/>", "<r a='1'/>", "<r z:a='1'/>", "<r t:h='1'/>", "<r xml:lang='en'/>", "<r xsi:nil='false'/>", "<r xsi:other='1'/>", "<r xsi:type='t:none'/>", "<r><z:u><z:v xsi:type='xs:int'>x</z:v></z:u></r>",
                "<r><z:u xsi:type='xs:ID'>a</z:u><z:u xsi:type='xs:ID'>a</z:u></r>", "<r><z:u xsi:type='xs:ID'>a</z:u><z:u xsi:type='xs:ID'>b</z:u></r>", "<r><z:u xsi:type='xs:IDREF'>a</z:u><z:u xsi:type='xs:ID'>a</z:u></r>", "<r><z:u xsi:type='xs:IDREF'>a</z:u></r>", "<r><z:u xsi:type='xs:IDREFS'>a b</z:u><z:u xsi:type='xs:ID'>a</z:u></r>", "<r><z:u xsi:type='xs:IDREFS'>a a</z:u><z:u xsi:type='xs:ID'> a </z:u></r>", "<r><z:u xsi:type='xs:ENTITY'>a</z:u></r>");
        }
        String simple = "<xs:element name='r' type='t:T'/><xs:simpleType name='T'><xs:restriction base='xs:%s'>%s</xs:restriction></xs:simpleType>";
        for (String type : List.of("date", "string", "normalizedString", "token"))
            schema("words-" + type, simple.formatted(type, type.equals("date") ? "" : "<xs:minLength value='9'/>"), "<r> </r>", "<r>  \n </r>", "<r> x </r>", "<r>\n  x  y </r>", "<r></r>", "<r> <!--c-->  </r>", "<r>1<u/>2</r>", "<r><u/>2</r>");
        for (String type : TYPES.subList(TYPES.indexOf("integer"), TYPES.indexOf("double")))
            schema("words-" + type, simple.formatted(type, ""), "<r>x</r>", "<r>0</r>", "<r>-1</r>", "<r>1</r>", "<r>99999999999999999999</r>", "<r>-99999999999999999999</r>", "<r>+0200</r>", "<r> </r>");
        for (String bound : List.of("100", "100.50", "-0", "0.10", "007", "+5", "1000000000000", "0.0001", ".5", "-2.50"))
            for (String facet : List.of("minInclusive", "minExclusive"))
                schema("words-" + facet + bound, simple.formatted("decimal", "<xs:" + facet + " value='" + bound + "'/>"), "<r>-9999999</r>");
        schema("words-max", simple.formatted("decimal", "<xs:maxInclusive value='100'/>"), "<r>200</r>");
        schema("words-less", simple.formatted("decimal", "<xs:maxExclusive value='100'/>"), "<r>200</r>");
        schema("words-of-integer", simple.formatted("positiveInteger", "<xs:maxInclusive value='+0100'/>"), "<r>200</r>", "<r>0</r>");
        schema("words-values", simple.formatted("decimal", "<xs:enumeration value='1.0'/><xs:enumeration value='2'/>"), "<r>3</r>");
        schema("words-integers", simple.formatted("integer", "<xs:enumeration value='1'/><xs:enumeration value='+2'/>"), "<r>3</r>");
        schema("words-complex", "<xs:element name='r'><xs:complexType><xs:simpleContent><xs:extension base='xs:positiveInteger'><xs:attribute name='a' form='qualified' type='xs:positiveInteger' use='required'/></xs:extension></xs:simpleContent></xs:complexType></xs:element>",
            "<r> </r>", "<r>0</r>", "<r t:a=' '>1</r>", "<r t:a='0'>1</r>", "<r t:a=' x '>1</r>", "<r a='1'>1</r>", "<r t:a='1'>1<u/></r>", "<r t:a='1'>1</r>");
        schema("words-unnamed", "<xs:simpleType name='Code'><xs:restriction base='xs:token'><xs:maxLength value='3'/></xs:restriction></xs:simpleType><xs:complexType name='Coded'><xs:simpleContent><xs:extension base='t:Code'><xs:attribute name='a' type='xs:int'/></xs:extension></xs:simpleContent></xs:complexType>"
            + "<xs:complexType name='Short'><xs:simpleContent><xs:restriction base='t:Coded'><xs:maxLength value='2'/></xs:restriction></xs:simpleContent></xs:complexType>"
            + "<xs:element name='r'><xs:complexType><xs:sequence><xs:choice maxOccurs='9'><xs:element name='s' type='t:Short'/><xs:element name='o'><xs:complexType><xs:sequence><xs:element name='i'><xs:simpleType><xs:restriction base='xs:int'><xs:maxInclusive value='5'/></xs:restriction></xs:simpleType></xs:element></xs:sequence>"
            + "<xs:attribute name='b'><xs:simpleType><xs:restriction base='xs:string'><xs:pattern value='[a-c]+'/></xs:restriction></xs:simpleType></xs:attribute></xs:complexType></xs:element></xs:choice></xs:sequence></xs:complexType></xs:element>",
            "<r><s>abc</s></r>", "<r><s>abcd</s></r>", "<r><o><i>6</i></o></r>", "<r><o b='x'><i>1</i></o></r>", "<r><o b='a'><i>1</i></o></r>");
        schema("words-of-decimal", simple.formatted("decimal", "<xs:minInclusive value='-5'/><xs:maxInclusive value='5'/><xs:totalDigits value='3'/><xs:fractionDigits value='1'/><xs:pattern value='[0-9.]+'/><xs:pattern value='-.*'/>"),
            "<r>x</r>", "<r>-x</r>", "<r>1..2</r>", "<r>123.45</r>", "<r>99.5</r>", "<r>-99.5</r>", "<r>1234</r>", "<r>4.5</r>", "<r/>");
        schema("words-of-string", simple.formatted("string", "<xs:minLength value='2'/><xs:maxLength value='4'/><xs:pattern value='[a-z]+'/>"), "<r>A</r>", "<r>a</r>", "<r>abcde</r>", "<r>ABCDE</r>", "<r>abc</r>", "<r> abc</r>");
        schema("words-restricted", "<xs:element name='r' type='t:C'/><xs:simpleType name='A'><xs:restriction base='xs:int'><xs:minInclusive value='0'/><xs:maxInclusive value='50'/><xs:pattern value='[0-9]*'/></xs:restriction></xs:simpleType><xs:simpleType name='B'><xs:restriction base='t:A'><xs:maxInclusive value='9'/></xs:restriction></xs:simpleType>"
            + "<xs:simpleType name='C'><xs:restriction base='t:B'><xs:minInclusive value='3'/><xs:pattern value='[1-9]*'/></xs:restriction></xs:simpleType>", "<r>1</r>", "<r>5</r>", "<r>12</r>", "<r>99</r>", "<r>99999999999</r>", "<r>0</r>", "<r>-1</r>", "<r>x</r>", "<r/>");
        String several = "<xs:element name='r' type='t:T'/><xs:simpleType name='I'><xs:restriction base='xs:int'><xs:maxInclusive value='9'/></xs:restriction></xs:simpleType><xs:simpleType name='V'>%s</xs:simpleType><xs:simpleType name='T'><xs:restriction base='t:V'>%s</xs:restriction></xs:simpleType>";
        schema("words-list", several.formatted("<xs:list itemType='t:I'/>", "<xs:minLength value='2'/><xs:maxLength value='3'/>"), "<r>1</r>", "<r>1 2</r>", "<r> 1  2 3 4 </r>", "<r>1 20</r>", "<r>1 x</r>", "<r/>");
        schema("words-union", several.formatted("<xs:union memberTypes='t:I xs:date'/>", "<xs:pattern value='[0-9-]+'/>"), "<r>1</r>", "<r>20</r>", "<r>2026-01-02</r>", "<r>2026-02-30</r>", "<r>x</r>", "<r/>");
        schema("words-instance", "<xs:element name='r'><xs:complexType><xs:sequence><xs:element name='n' type='xs:int' nillable='true' minOccurs='0'/></xs:sequence></xs:complexType></xs:element>", "<r xsi:nil=' yes '/>", "<r><n xsi:nil='ja'>1</n></r>", "<r xsi:nil=''/>",
            "<r xsi:schemaLocation='urn:a http://[bad  x'/>", "<r xsi:noNamespaceSchemaLocation=' http://[bad '/>", "<r xsi:noNamespaceSchemaLocation=' a '/>");
        schema("words-pattern-space", simple.formatted("decimal", "<xs:pattern value='[0-9]+\\.[0-9]{2}'/>"), "<r> 12 </r>", "<r> 1\n 2 </r>", "<r> 1.20 </r>");
        schema("words-pattern-space-token", simple.formatted("token", "<xs:pattern value='[a-c] [a-c]'/>"), "<r> a  b </r>", "<r> a  d </r>");
        schema("words-language", simple.formatted("language", ""), "<r>en-GB</r>", "<r>en_GB</r>", "<r> en GB </r>", "<r/>");
        String ids = "<xs:element name='r'><xs:complexType mixed='true'><xs:sequence><xs:element ref='t:r' minOccurs='0' maxOccurs='unbounded'/></xs:sequence><xs:attribute name='id' type='t:id'/><xs:attribute name='to' type='xs:IDREF'/><xs:attribute name='all' type='xs:IDREFS'/></xs:complexType></xs:element>"
            + "<xs:simpleType name='id'><xs:restriction base='xs:ID'><xs:maxLength value='3'/></xs:restriction></xs:simpleType>";
        schema("ids", ids, "<r id='a'/>", "<r id='a'><r id='a'/></r>", "<r id='a'><r id=' a '/></r>", "<r id='a'><r id='b'/><r id='a'/></r>", "<r to='a' id='a'/>", "<r to='a'><r id='a'/></r>", "<r to='a'/>", "<r all='a b'><r id='a'/><r id='b'/></r>", "<r all='a b'><r id='a'/></r>", "<r all=''/>", "<r id='abcd'/>", "<r id='abcd' to='abcd'/>", "<r id='1'/>", "<r id='1' to='1'/>", "<r id='A' to='a'/>");
        String length = "<xs:element name='r'><xs:simpleType><xs:restriction base='xs:%s'><xs:maxLength value='3'/></xs:restriction></xs:simpleType></xs:element>";
        schema("length-string", length.formatted("string"), "<r>abc</r>", "<r>abcd</r>", "<r>ab\uD83D\uDC9B</r>", "<r>a\uD83D\uDC9B</r>", "<r>\u00E9\u00E9\u00E9</r>", "<r> a </r>", "<r> ab </r>", "<r>a&#13;b</r>");
        schema("length-token", length.formatted("token"), "<r> abc </r>", "<r>a  b</r>", "<r>a  b c</r>", "<r>\uD83D\uDC9B\uD83D\uDC9B</r>");
        schema("length-uri", length.formatted("anyURI"), "<r>abc</r>", "<r>\u00E9\u00E9\u00E9</r>", "<r>abcd</r>", "<r>a b</r>");
        schema("length-base64Binary", length.formatted("base64Binary"), "<r>YWJj</r>", "<r>YWJjYQ==</r>", "<r>YQ==</r>", "<r>Y W J j</r>");
        schema("length-hexBinary", length.formatted("hexBinary"), "<r>010203</r>", "<r>01020304</r>");
        schema("length-QName", length.formatted("QName"), "<r>t:abcd</r>", "<r>xyz</r>");
        schema("length-NMTOKENS", length.formatted("NMTOKENS"), "<r>a b c</r>", "<r>a b c d</r>", "<r>abcd</r>");
        String bounds = "<xs:element name='r'><xs:simpleType><xs:restriction base='xs:%s'><xs:%s value='%s'/></xs:restriction></xs:simpleType></xs:element>";
        schema("bound-decimal", bounds.formatted("decimal", "maxInclusive", "100"), "<r>100</r>", "<r>100.0000000000000000000000000000001</r>", "<r>1E2</r>", "<r>99.99999999999999999999999999</r>", "<r>-1" + "0".repeat(50) + "</r>", "<r>1" + "0".repeat(50) + "</r>");
        for (String facet : List.of("minInclusive", "maxInclusive", "minExclusive", "maxExclusive")) {
            schema("words-date-" + facet, bounds.formatted("date", facet, "2050-01-01"), "<r>2049-12-31</r>", "<r>2050-01-01</r>", "<r>2050-01-02</r>", "<r>2050-01-01Z</r>", "<r>2049-12-31Z</r>", "<r>2049-12-31+14:00</r>", "<r>2049-12-31-14:00</r>", "<r>2049-12-30Z</r>",
                "<r>2050-01-02Z</r>", "<r>2050-01-02-01:00</r>", "<r>2050-01-02+10:00</r>", "<r>2050-01-02+11:00</r>", "<r>-2050-01-01</r>", "<r>12050-01-01</r>", "<r> 2050-01-02\n</r>", "<r>2050-02-30</r>", "<r/>");
            schema("words-dateTime-" + facet, bounds.formatted("dateTime", facet, "2025-09-01T00:00:00Z"), "<r>2025-09-01T00:00:00Z</r>", "<r>2025-08-31T24:00:00Z</r>", "<r>2025-08-31T23:59:59Z</r>", "<r>2025-08-31T23:59:59.999Z</r>", "<r>2025-09-01T00:00:00.000Z</r>", "<r>2025-09-01T00:00:00.001Z</r>",
                "<r>2025-09-01T01:30:00+01:30</r>", "<r>2025-09-01T01:30:00+01:31</r>", "<r>2025-08-31T22:30:00-01:31</r>", "<r>2025-09-01T00:00:00</r>", "<r>2025-08-31T09:59:59</r>", "<r>2025-08-31T10:00:00</r>", "<r>2025-08-31T10:00:01</r>", "<r>2025-09-01T14:00:00</r>", "<r>2025-09-01T14:00:01</r>", "<r>2025-09-01T14:00:00.5</r>", "<r>2024-02-29T12:00:00Z</r>", "<r>x</r>");
            schema("words-gYear-" + facet, bounds.formatted("gYear", facet, "1900"), "<r>1899</r>", "<r>1900</r>", "<r>1901</r>", "<r>1900Z</r>", "<r>1899Z</r>", "<r>1901-05:00</r>", "<r>1900+14:00</r>", "<r>-1900</r>", "<r>12026</r>");
        }
        schema("bound-dateTime-local", bounds.formatted("dateTime", "maxInclusive", "2025-03-01T12:00:00.5"), "<r>2025-03-01T12:00:00.5</r>", "<r>2025-03-01T12:00:00.50</r>", "<r>2025-03-01T12:00:00.51</r>", "<r>2025-03-01T12:00:00.499</r>", "<r>2025-03-01T12:00:00</r>", "<r>2025-02-28T21:59:59Z</r>", "<r>2025-02-28T22:00:01Z</r>", "<r>2025-03-01T11:00:00+14:00</r>");
        schema("bound-double", bounds.formatted("double", "minExclusive", "0"), "<r>0</r>", "<r>-0</r>", "<r>1E-400</r>", "<r>NaN</r>", "<r>INF</r>", "<r>1</r>");
        String enumeration = "<xs:element name='r'><xs:simpleType><xs:restriction base='xs:%s'><xs:enumeration value='%s'/></xs:restriction></xs:simpleType></xs:element>";
        schema("enumeration-decimal", enumeration.formatted("decimal", "1.0"), "<r>1</r>", "<r>1.00</r>", "<r>+1</r>", "<r>01.0</r>", "<r>1.01</r>");
        schema("enumeration-token", enumeration.formatted("token", "a b"), "<r> a  b </r>", "<r>a b</r>", "<r>A b</r>");
        schema("enumeration-string", enumeration.formatted("string", "a"), "<r>a</r>", "<r> a</r>", "<r></r>");
        schema("enumeration-double", enumeration.formatted("double", "1"), "<r>1.0</r>", "<r>1E0</r>", "<r>2</r>");
        String digits = "<xs:element name='r'><xs:simpleType><xs:restriction base='xs:decimal'><xs:totalDigits value='4'/><xs:fractionDigits value='2'/></xs:restriction></xs:simpleType></xs:element>";
        schema("digits", digits, "<r>12.34</r>", "<r>123.45</r>", "<r>1.234</r>", "<r>1.230</r>", "<r>0012.34</r>", "<r>0.12</r>", "<r>.1234</r>", "<r>12.3400</r>", "<r>12345</r>", "<r>-1234</r>", "<r>1234.0</r>", "<r>0.00</r>", "<r>00000</r>");
        String patterns = "<xs:element name='r'><xs:simpleType><xs:restriction base='xs:%s'><xs:pattern value='%s'/></xs:restriction></xs:simpleType></xs:element>";
        schema("pattern-digit", patterns.formatted("string", "\\d+"), "<r>12</r>", "<r>\u0661</r>", "<r>1 2</r>", "<r>12\n</r>");
        schema("pattern-dot", patterns.formatted("string", "a.b"), "<r>axb</r>", "<r>a\nb</r>", "<r>a\uD83D\uDC9Bb</r>", "<r>xaxbx</r>", "<r>a&#13;b</r>");
        schema("pattern-word", patterns.formatted("string", "\\w*\\s?[^\\i]?"), "<r>ab c</r>", "<r>ab 1</r>", "<r>a_b</r>", "<r>\u00E9 -</r>", "<r>a\u00A01</r>", "<r>$ 1</r>", "<r>a-</r>");
        schema("pattern-name", patterns.formatted("string", "\\i\\c*"), "<r>a-b</r>", "<r>1a</r>", "<r>\u00E9</r>", "<r>a\u0387</r>", "<r>a\u00B2</r>", "<r>a:b</r>");
        schema("pattern-class", patterns.formatted("string", "[a-z-[aeiou]]+\\p{Lu}?"), "<r>bcd</r>", "<r>abc</r>", "<r>bA</r>", "<r>b\u00C9</r>");
        schema("pattern-basic-latin", patterns.formatted("string", "(\\p{IsBasicLatin}{1,4})"), "<r>ab~</r>", "<r>a\n</r>", "<r>\u007F</r>", "<r>\u0080</r>", "<r>\u00E9</r>", "<r>abcde</r>", "<r/>");
        schema("pattern-latin", patterns.formatted("string", "[\\p{IsBasicLatin}\\p{IsLatin-1Supplement}]{1,4}"), "<r>a\u00E9\u0080</r>", "<r>\u00FF</r>", "<r>\u0100</r>", "<r>\u20AC</r>", "<r>\uD83D\uDE00</r>", "<r>a&#13;b</r>");
        schema("pattern-not-latin", patterns.formatted("string", "\\P{IsBasicLatin}\\P{IsLatin-1Supplement}"), "<r>\u00E9a</r>", "<r>\u00E9\u00E9</r>", "<r>aa</r>", "<r>\u0100\u0100</r>");
        schema("pattern-mail", patterns.formatted("string", "([!#-&apos;*+/-9=?A-Z^-~-]+(\\.[!#-&apos;*+/-9=?A-Z^-~-]+)*|&quot;(\\[\\]!#-[^-~ \\t]|(\\\\[\\t -~]))+&quot;)@([!#-&apos;*+/-9=?A-Z^-~-]+(\\.[!#-&apos;*+/-9=?A-Z^-~-]+)*|\\[[\\t -Z^-~]*\\])"),
            "<r>a@b.it</r>", "<r>A.b-c_d@e-f.it</r>", "<r>a b@c.it</r>", "<r>a@@b</r>", "<r>a</r>", "<r>.a@b</r>", "<r>a&amp;b~@c</r>", "<r>\u00E9@b.it</r>", "<r>a@[1.2.3.4]</r>", "<r>a(b)@c</r>", "<r>\"[]!#-a\"@b</r>", "<r>\"\\a\"@b</r>", "<r>\"a\"@b</r>", "<r>sdi01@pec.fatturapa.it</r>", "<r>a]@b</r>", "<r>a[@b</r>", "<r>a\\@b</r>");
        schema("pattern-anchor", patterns.formatted("string", "^a$"), "<r>a</r>", "<r>^a$</r>");
        schema("pattern-token", patterns.formatted("token", "a b"), "<r> a  b </r>", "<r>a b</r>");
        schema("pattern-decimal", patterns.formatted("decimal", "[0-9]+\\.[0-9]{2}"), "<r>1.20</r>", "<r>1.2</r>", "<r> 1.20 </r>");
        String content = "<xs:element name='r'><xs:complexType><xs:sequence><xs:element name='a' type='xs:string' minOccurs='0' maxOccurs='2'/><xs:choice minOccurs='0'><xs:element name='b' nillable='true' type='xs:int'/><xs:element name='c' default='5' type='xs:int'/></xs:choice><xs:element name='e' minOccurs='0'><xs:complexType/></xs:element><xs:element name='f' fixed='1.0' type='xs:decimal' minOccurs='0'/></xs:sequence></xs:complexType></xs:element>";
        schema("content", content, "<r/>", "<r> </r>", "<r>x</r>", "<r>&#160;</r>", "<r><![CDATA[ ]]></r>", "<r><!-- x --><?p?></r>", "<r><a/><a/></r>", "<r><a/><a/><a/></r>", "<r><b>1</b></r>", "<r><b/></r>", "<r><b xsi:nil='true'/></r>", "<r><b xsi:nil='1'> </b></r>", "<r><b xsi:nil='true'><!-- x --></b></r>", "<r><b xsi:nil=' true '/></r>", "<r><b xsi:nil='TRUE'/></r>", "<r><c/></r>", "<r><c></c></r>", "<r><c> </c></r>", "<r><c><!-- x --></c></r>", "<r><c>x</c></r>", "<r><b>1</b><c>1</c></r>", "<r><e/></r>", "<r><e> </e></r>", "<r><e><!-- x --></e></r>", "<r><e><![CDATA[]]></e></r>",
            "<r><f>1</f></r>", "<r><f>1.00</f></r>", "<r><f/></r>", "<r><f>2</f></r>", "<r><a z:x='1'/></r>", "<r><a x='1'/></r>", "<r><a><z:u/></a></r>", "<r><b><z:u/></b></r>", "<r><b>1<!-- x -->2</b></r>", "<r><b>1<?p?>2</b></r>", "<r><b><![CDATA[1]]>2</b></r>", "<r><a xsi:type='xs:int'>1</a></r>", "<r><a xsi:type='xs:token'>1</a></r>", "<r><b xsi:type='xs:byte'>1000</b></r>", "<r><b xsi:type=' xs:byte '>1</b></r>", "<r><z:a/></r>", "<z:r/>", "<b/>");
        String uses = "<xs:attribute name='g' type='xs:int' fixed='1'/><xs:element name='r'><xs:complexType><xs:attribute name='a' use='required' type='xs:int'/><xs:attribute name='f' fixed='1' type='xs:decimal'/><xs:attribute name='p' type='xs:token' default='x'/><xs:attribute ref='t:g'/></xs:complexType></xs:element>";
        schema("attributes", uses, "<r a='1'/>", "<r/>", "<r a=''/>", "<r a=' 1 '/>", "<r a='1' f='1.0'/>", "<r a='1' f='2'/>", "<r a='1' t:g='1'/>", "<r a='1' t:g='2'/>", "<r a='1' g='1'/>", "<r t:a='1'/>", "<r a='1' p='a  b'/>", "<r a='1' xml:lang='en'/>", "<r a='1' xsi:nil='false'/>", "<r a='1' xsi:nil='true'/>", "<r a='1' xsi:type='t:none'/>", "<r a='1' xsi:foo='1'/>");
    }

    public static void main(String[] args) throws Exception {
        Path dir = Path.of(args[0]);
        values();
        var validators = new LinkedHashMap<String, Validator>();
        for (String t : TYPES) validators.put(t, SchemaFactory.newInstance(XMLConstants.W3C_XML_SCHEMA_NS_URI).newSchema(new StreamSource(new StringReader(
            "<xs:schema xmlns:xs='http://www.w3.org/2001/XMLSchema'><xs:element name='e' type='xs:" + t + "'/></xs:schema>"))).newValidator());
        var out = new StringBuilder();
        for (String v : values) {
            var taken = new StringJoiner(",");
            for (var e : validators.entrySet()) if (valid(e.getValue(), "<e xmlns:x='urn:x'>" + quote(v) + "</e>")) taken.add(e.getKey());
            out.append(escape(v)).append('\t').append(taken).append('\n');
        }
        Files.writeString(dir.resolve("datatypes.tsv"), out);
        schemas();
        Files.writeString(dir.resolve("schemas.tsv"), schemas);
    }
}
