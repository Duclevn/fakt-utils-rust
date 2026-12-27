// What Saxon answers to XPath expressions that rules use or could use, for crates/fakt-xpath/src/tests.rs.
//
//   java -cp fakt-utils-cli.jar Expressions.java FOLDER
//
// writes FOLDER/expressions.tsv: the expression, a tab, and its items as "type value", or "error".
import java.io.*;
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import java.util.*;
import java.util.jar.JarFile;
import java.util.regex.Pattern;
import javax.xml.transform.stream.StreamSource;
import net.sf.saxon.lib.Feature;
import net.sf.saxon.s9api.*;

class Expressions {
    static final String DOCUMENT = "<r xmlns:p='urn:p'><a n='01'>1</a><a n='02'>2</a><b>02</b><c/><d> 7 </d><e>1.50</e><p:f>x</p:f><g> a  b </g><!--c--><?pi ok?><h>2024-02-29</h><i>1e2</i><j>true</j><k>-0.00</k><l>0.00</l><m>1,5</m><n>384</n></r>";
    static final Set<String> expressions = new LinkedHashSet<>();

    static void add(String lines) {
        lines.lines().filter(l -> !l.isBlank()).forEach(expressions::add);
    }

    static String quoted(String s) {
        return "'" + s.replace("'", "''") + "'";
    }

    public static void main(String... args) throws Exception {
        add("""
            ()
            boolean(())
            boolean((1,2))
            boolean(/r/a)
            boolean((/r/a,1))
            boolean('false')
            boolean(xs:date('2024-01-01'))
            not(())
            not(/r/zz)
            exists('')
            empty(/r/c)
            count(/r/a)
            count((1,2,()))
            true() and false() or true()
            string(/r/a)
            string(())
            string(/r/c)
            string(1.50)
            string(1e0)
            string(1e6)
            string(1e7)
            string(123456.789e0)
            string(1234567.89e0)
            string(1.5e-7)
            string(-0e0)
            string(true())
            data(/r/e)
            number(('1','2'))
            number(/r/d)
            number(/r/c)
            number(/r/i)
            number(true())
            number(())
            normalize-space(/r/g)
            normalize-space(())
            normalize-space(/r/a)
            string-length(/r/g)
            string-length('\ud801\udc00\ud83d\udc9ba')
            string-length(())
            concat((),1,'a')
            concat(1.50,1e0,true())
            concat(/r/a,'x')
            string-join(reverse(('a','b')),',')
            string-join(/r/a,'-')
            string-join((1,2.50),'-')
            string-join((),'-')
            starts-with((),())
            starts-with('abc','')
            ends-with('A','a')
            contains('x','')
            contains('','x')
            contains(' EUR ',concat(' ','EUR',' '))
            substring-after('abc','')
            substring-after('a:b:c',':')
            substring-before('abc','d')
            substring-before('abc','')
            substring-before('a:b:c',':')
            substring('\ud83d\udc9bABC',1.5,2.5)
            substring('12345',0,3)
            substring('12345',-1.5,3)
            substring('12345',1.5)
            substring('12345',2.5,1.5)
            substring('12345',2,-1)
            substring('12345',7)
            substring('12345',xs:double('-INF'))
            substring('12345',xs:double('-INF'),xs:double('INF'))
            substring('123',number('x'))
            substring('123',1,number('x'))
            substring((),1)
            upper-case('\u00df\u0069\u0131\ufb03')
            upper-case(())
            lower-case('\u03a3\u039f\u03a3\u0130')
            lower-case('ABC')
            translate('abba','aba','XYZ')
            translate('a-b c','- ','')
            translate('abc','c\ud83d\udc9b','\ud83d\udc9bx')
            codepoints-to-string((65,128512))
            codepoints-to-string(0)
            codepoints-to-string(55296)
            codepoints-to-string(())
            string-to-codepoints('a\ud83d\udc9b')
            string-to-codepoints('')
            replace('AA','(a)','$1-','i')
            replace('ab','a*','X')
            replace('ab','(a)','$12')
            replace('ab','(a)','$2')
            replace('ab','(a)','$0$0')
            replace('ab','a','$')
            replace('ab','a','\\$')
            replace('ab','a','\\\\')
            replace('ab','a','\\x')
            replace('a b','\\s','')
            replace('a\u00a0b','\\s','')
            replace('a.b','.','x')
            replace('a.b','.','x','q')
            replace('a.b','.','$1','q')
            tokenize('aXbx','x','i')
            tokenize('  b  a ')
            tokenize('  b  a ','\\s')
            tokenize(' b  a ','\\s+')
            tokenize('',',')
            tokenize((),',')
            tokenize('abc','.*')
            tokenize('a,b',',')
            tokenize(',a,,b,',',')
            abs(-1.5)
            abs(())
            abs(-3)
            abs('x')
            sum(())
            sum((),())
            sum((),0.0)
            sum(/r/a)
            sum(/r/g)
            sum(/r/c)
            sum((0.1,0.2))
            sum((0.1e0,0.2))
            sum((1,2))
            sum((1,'a'))
            sum('a')
            sum(/r/a/xs:decimal(.))
            avg((1,2))
            avg((1,2,2))
            avg(())
            avg(/r/a)
            max(())
            max((3,number('NaN')))
            max((1,2.5))
            max((1,2.5,2e0))
            max(/r/a)
            max(('a','b'))
            min((1,2.5,2e0))
            min((3,1.0))
            min((xs:date('2024-02-01'),xs:date('2024-01-01')))
            distinct-values((1,1.0,1e0,'1',xs:untypedAtomic('1')))
            distinct-values((number('x'),number('y')))
            distinct-values(/r/a/@n)
            distinct-values(/r/*/string-length(.))
            count(distinct-values(('a','A','a')))
            reverse((1,2,3))
            index-of((1,2,1),1)
            index-of(('1','2'),1)
            index-of((/r/a,3),'2')
            subsequence((1,2,3,4),2,2)
            subsequence((1,2,3,4),2.5)
            subsequence((1,2,3,4),0,2)
            insert-before((1,2,3),2,(8,9))
            insert-before((1,2,3),0,9)
            insert-before((1,2,3),7,9)
            insert-before((),1,1)
            insert-before((1,2),(),9)
            insert-before((1,2),xs:untypedAtomic('2'),9)
            insert-before((1,2),1.0,9)
            remove((1,2,3),2)
            remove((1,2,3),0)
            remove((1,2,3),4)
            remove((1,2,3),())
            exactly-one(())
            exactly-one((1,2))
            zero-or-one((1,2))
            one-or-more(())
            deep-equal((1,2),(1,2.0))
            deep-equal('1',1)
            deep-equal(/r/a[1],/r/a[1])
            deep-equal(/r/a[1],/r/a[2])
            deep-equal((),())
            every $x in () satisfies false()
            some $x in () satisfies true()
            some $x in (1,2) satisfies $x = 2
            every $x in (1,2) satisfies $x > 0
            every $x in (1,2), $y in (3,4) satisfies $x < $y
            some $x in /r/a, $y in /r/b satisfies $x = $y
            some $x in /r/a satisfies number($x) = number(/r/b)
            for $i in 1 to 3 return if ($i mod 2=1) then $i else ()
            for $i in (1,2), $j in (1 to $i) return $i*10+$j
            1 to 0
            (1 to 3)[2]
            (1 to 3)[last()]
            (1 to 3)[. > 1]
            (1 to 5)[position() < 3]
            ('a','b')[2]
            (/r/a)[1.0]
            (/r/a)[1.5]
            /r/a['x']
            /r/a[/r/zz]
            /r/a[2]/@n
            /r/a[@n='02']
            /r/*[3]
            /r/*[last()]
            //a[1]
            (//a)[last()]
            name(/r/b)
            name(/r/*:f)
            local-name(/r/*:f)
            namespace-uri(/r/*:f)
            name(/r/a[1]/@n)
            local-name(/r/a[1]/@n)
            namespace-uri(/r)
            name(/r/zz)
            name(/)
            local-name(/r/a)
            count(/r/a | //a)
            count(/r/* except /r/a)
            count(/r/* intersect /r/a)
            count(/r/b/ancestor-or-self::*)
            name(/r/b/preceding-sibling::*[1])
            name(/r/b/preceding::*[1])
            name(/r/b/following::*[1])
            name(/r/a[1]/following-sibling::*[last()])
            count(/r/a/parent::node())
            count(/r/a/ancestor::node())
            count(/r/child::element()/self::a)
            count(/r//text() | /r/comment() | /r/processing-instruction())
            count(/r/node())
            count(/r/attribute::*)
            count(//@*)
            count(/r/descendant::*)
            /r/a[1] is /r/a[last()]
            /r/a[1] is /r/a[1]
            /r/a[1] << /r/b
            /r/a[1] >> /r/b
            () is /r/a
            /r/a/string()
            /r/a/number()
            /r/a/(. + 1)
            /r/(a|b)
            /r/a = 2
            /r/a != 2
            /r/a eq '2'
            /r/b = 2
            /r/b eq 2
            /r/b = '2'
            /r/b eq '02'
            /r/b = xs:untypedAtomic('2')
            /r/a[1] = true()
            /r/j = true()
            /r/g = true()
            /r/c = 0
            /r/c = ''
            /r/g = 1
            /r/h = xs:date('2024-02-29')
            /r/h > xs:date('2024-02-01')
            /r/h > '2024-02-01'
            /r/a < /r/b
            /r/d > 6
            /r/d + 1
            /r/a[1] + /r/b
            /r/a + 1
            /r/c + 1
            /r/zz + 1
            /r/i * 2
            - /r/a[1]
            + /r/b
            () = ()
            () != ()
            () = 1
            () ne 1
            () * 2
            (1,2) = (2,3)
            (1,2) != (1,2)
            (1,'a') = 'a'
            1 = 'a'
            1 eq '1'
            'a' lt 'b'
            'a' = ('b','a')
            '10' < '9'
            '\uffff' < '\ud83d\udc9b'
            true() = 1
            true() > false()
            true() + 1
            'a' + 1
            '1' + 1
            if (()) then 1 else 2
            if ('0') then 1 else 2
            if (0) then 1 else 2
            1 instance of xs:integer
            1 instance of xs:decimal
            1.0 instance of xs:integer
            /r/a instance of element()+
            '1' cast as xs:integer
            () cast as xs:integer?
            () cast as xs:integer
            () castable as xs:integer
            () castable as xs:integer?
            /r/a castable as xs:integer
            /r/a[1] castable as xs:integer
            xs:decimal(())
            xs:date(())
            xs:decimal(/r/a)
            xs:decimal(/r/c)
            xs:decimal(/r/d)
            xs:decimal(/r/i)
            xs:decimal(/r/e)
            xs:double(/r/i)
            xs:integer(-2.5)
            xs:integer(2.5e0)
            xs:integer(1e20)
            xs:integer(number('x'))
            xs:decimal(1e-2)
            xs:decimal(0.1e0)
            xs:decimal(sum(/r/a))
            xs:decimal(1e20)
            xs:decimal(number('x'))
            xs:decimal(true())
            xs:string(/r/b)
            xs:string(1.10)
            xs:boolean(2)
            xs:boolean(number('x'))
            xs:boolean(0.0)
            xs:date('2024-02-29Z')
            xs:date('2024-02-29+14:00') lt xs:date('2024-02-29-12:00')
            xs:date('2024-02-29+07:00') eq xs:date('2024-02-29-05:00')
            xs:date('2024-02-29') lt xs:date('2024-03-01')
            xs:date('2024-02-29') = '2024-02-29'
            year-from-date(xs:date('2024-02-29'))
            month-from-date(xs:date('2024-02-29Z'))
            day-from-date(xs:date(/r/h))
            year-from-date(())
            string(xs:date('2024-02-29-00:00'))
            string(xs:date('2024-02-29+05:30'))
            format-integer(7,'00')
            format-integer(0,'00')
            format-integer(123,'00')
            format-integer(-7,'00')
            format-integer((),'00')
            xs:integer('3') + xs:integer('4')
            (100 - 1.5) * 2
            10 - 2 - 3
            2 * 3 + 4 div 2
            -2 * 3
            - 2.50
            -(-3)
            """);
        // An operand that cannot be computed. Nothing here turns on the sign of zero, where Saxon departs from the standard.
        add("""
            /r/n[/r/m = 384 and /r/none]
            /r/n[/r/m = 384 and . = 1]
            /r/n[. = 1 and /r/m = 384]
            count(/r/n[/r/m = 384 and /r/none])
            exists(/r/n[/r/m = 384 and . = 1])
            /r/n[/r/m = 384 or . = 384]
            /r/n[not(/r/m = 384 or . = 384)]
            /r/n[not(/r/m = 384 and . = 384)]
            /r/n[not(/r/m = 384 and . = 1)]
            not(/r/m = 384 and /r/none)
            not(/r/m = 384 or /r/n)
            if (/r/m = 384 and /r/none) then 1 else 2
            if (/r/m = 384 or /r/n) then 1 else 2
            every $x in /r/n satisfies ($x = 384 or /r/m = 384)
            every $x in /r/n satisfies (/r/m = 384 or $x = 384)
            some $x in /r/n satisfies (/r/m = 384 and $x = 1)
            some $x in /r/n satisfies ($x = 1 and /r/m = 384)
            /r/n[/r/m = 384][. = 1]
            /r/n[. = 1][/r/m = 384]
            for $x in /r/n[/r/m = 384 and . = 1] return 5
            (/r/m = 384 and /r/none) = false()
            boolean(/r/m = 384 and /r/none)
            /r/m = 384 and /r/m = 5 or true()
            (/r/m = 384 or /r/n) and /r/n
            /r/m = 384 or /r/m = 385
            /r/m = 384 and /r/m = 385
            /r/n = (1, 384) or /r/m = 1
            /r/m = (1, 2)
            (/r/m, /r/n) = 384
            (/r/n, /r/m) = 384
            (1,5) = /r/m
            1.5 > xs:untypedAtomic('INF')
            xs:untypedAtomic('') = 1
            xs:untypedAtomic('1.') = 1
            xs:untypedAtomic(' 1 ') = 1
            xs:untypedAtomic('9223372036854775808') = 9223372036854775807
            xs:untypedAtomic('9223372036854775807') = 9223372036854775806
            xs:untypedAtomic('9007199254740993') = 9007199254740992
            xs:untypedAtomic('9007199254740993') = 9007199254740992.0
            /r/m = 384
            not(/r/m = 384)
            not(/r/m = 384) or /r/a
            not(/r/m = 384) or (/r/a)
            not(/r/m = 384) or /r/n
            not(/r/m = 384) or /r/none
            /r/m = 384 or /r/a
            /r/m = 384 or true()
            /r/m = 384 and /r/none
            /r/m = 384 and false()
            /r/m = 384 and /r/n = 1
            /r/m = 384 or /r/n = 384
            /r/m = 384 or exists(/r/n)
            /r/m = 384 or not(/r/none)
            number(/r/m) = 384 or /r/n
            xs:decimal(/r/m) = 1 or /r/n
            xs:decimal(/r/m) = 1 or count(/r/n) = 1
            /r/n or /r/m = 384
            /r/none and /r/m = 384
            /r/m = 384 or string-length(/r/n) = 3
            /r/m = 384 or /r/n = '384'
            /r/m = 384 or /r/n/text() = '384'
            /r/m = 384 or (/r/n and /r/a)
            not(/r/none) or /r/m = 384
            sum(/r/none)
            """);
        String[] numbers = { "0", "1", "3", "-7", "100", "9223372036854775807", "9223372036854775808", "0.0", "1.00", "2.50", "-0.005", "1000.00",
            "0.333333333333333333", "299.940000000000000003", "1e0", "0.1e0", "-2.5e0", "1e20", "0e0", "xs:decimal('1.00')", "xs:decimal('100')", "xs:decimal('100.00')", "xs:decimal('30.0')",
            "xs:double('INF')", "xs:double('NaN')", "xs:untypedAtomic('4.0')", "xs:untypedAtomic('x')", "()" };
        for (String a : numbers) {
            for (String b : numbers) {
                for (String op : new String[] { "+", "-", "*", "div", "idiv", "mod", "=", "lt" }) {
                    expressions.add(a + " " + op + " " + b);
                }
            }
        }
        for (String a : new String[] { "0", "15", "-15", "150", "1.005", "-1.005", "1.015", "2.5", "-2.5", "0.5", "-0.5", "2.4999999999999999999", "1.005e0", "2.675e0", "-0.5e0", "0.49999999999999994e0", "0.5e0", "1.5e0", "2.5e0",
            "-2.5e0", "1e300", "1.0e-10", "4503599627370497.5e0", "9007199254740993e0", "1234.565e0", "1234.575e0", "10.235e0", "8.325e0", "0.285e0", "1.255e0", "33333.335e0", "-1.255e0", "xs:double('NaN')", "xs:double('-INF')", "xs:untypedAtomic('1.5')", "'1'", "()" }) {
            for (String f : new String[] { "round(%s)", "round(%s, 2)", "round(%s, 0)", "round(%s, -1)", "round-half-to-even(%s)", "round-half-to-even(%s, 2)", "floor(%s)", "ceiling(%s)", "string(%s)",
                "round(%s * 100) div 100", "round(%s * 10 * 10) div 100", "xs:decimal(%s)", "xs:integer(%s)" }) {
                expressions.add(f.formatted(a));
            }
        }
        Random random = new Random(2026);
        for (int i = 0; i < 1500; i++) {
            String[] n = new String[3];
            for (int k = 0; k < 3; k++) {
                int scale = random.nextInt(12) == 0 ? 18 : random.nextInt(5);
                n[k] = java.math.BigDecimal.valueOf(random.nextInt(10) == 0 ? random.nextLong() : random.nextInt(2_000_000) - 200_000, scale).toPlainString();
            }
            String d = "xs:decimal('%s')";
            expressions.add((d + " div " + d + " * " + d).formatted(n[0], n[1], n[2]));
            expressions.add((d + " * (" + d + " div " + d + ")").formatted(n[0], n[1], n[2]));
            expressions.add(("round(" + d + " * " + d + " * 10 * 10) div 100").formatted(n[0], n[1]));
            expressions.add("round(%s * %s div 100, 2)".formatted(n[0], n[1]));
            expressions.add("number('%s') * number('%s')".formatted(n[0], n[1]));
            expressions.add("round(xs:double('%s') * 100) div 100".formatted(n[0]));
            expressions.add("xs:decimal(sum((xs:double('%s'), xs:double('%s'))))".formatted(n[0], n[2]));
            expressions.add("xs:double('%s') = xs:decimal('%s')".formatted(n[0], n[0]));
        }
        String[] texts = { "", " ", "1", " 1 ", "+1", "-1", "01", "1.", ".5", "1.0", "1.50", "-0", "-0.0", "1e2", "1E-2", "1,5", "INF", "+INF", "-INF", "NaN", "inf", "true", "TRUE", "0", "false", "a", "\u00a01", "\u0661",
            "12345678901234567890", "0x1", "1 2", ".", "+", "--1", "2024-02-29", "2023-02-29", "2024-02-29Z", "2024-02-29+14:00", "2024-02-29+14:01", "2024-02-29+13:59", "2024-02-29-00:00", "02024-01-01", "12024-01-01",
            "0000-02-29", "-0001-01-01", "2024-2-9", "20240229", " 2024-02-29 ", "2024-02-29T00:00:00", "2024-13-01", "2024-02-29+1:00", "2024-02-29+07", "2024-02-29++7:00", "2024-02-29+07:00Z", "+2024-02-29", "999999-01-01" };
        for (String t : texts) {
            for (String type : new String[] { "decimal", "integer", "double", "boolean", "date", "string", "nonNegativeInteger", "positiveInteger", "int", "token", "normalizedString" }) {
                expressions.add("xs:" + type + "(" + quoted(t) + ")");
                expressions.add(quoted(t) + " castable as xs:" + type);
            }
            expressions.add("number(" + quoted(t) + ")");
        }
        for (String t : new String[] { "", " ", "10:15:00", " 10:15:00\n", "10:15", "1:15:00", "10:15:0", "24:00:00", "24:00:00.0", "24:00:01", "24:01:00", "25:00:00", "23:59:59", "23:59:60", "23:60:00", "10:15:00.", "10:15:00.5", "10:15:00.123456789012", "10:15:00Z", "10:15:00z",
            "10:15:00+04:00", "10:15:00-04:00", "10:15:00+14:00", "10:15:00+14:01", "10:15:00+14:59", "10:15:00+15:00", "10:15:00++4:00", "10:15:00+04:00Z", "10:15:00ZZ", "10:15:00+04:60", "10:15:00+4:00", "10:15:00+0400", "10:15:00.5+04:00", "10:15:00 Z", "10:15:00\u00a0", "T10:15:00", "-10:15:00", "+10:15:00", "101500", "2024-02-29T10:15:00", "2024-02-29", "noon", "\u0661\u0660:15:00" }) {
            expressions.add(quoted(t) + " castable as xs:time");
        }
        add("1 castable as xs:time\ntrue() castable as xs:time\n() castable as xs:time\n() castable as xs:time?\n/r/h castable as xs:time\n/r/a castable as xs:time\nxs:date('2024-02-29') castable as xs:time");
        // Every pattern of every stylesheet, on texts that could tell engines apart.
        Set<String> patterns = new TreeSet<>();
        String cli = Path.of(Processor.class.getProtectionDomain().getCodeSource().getLocation().toURI()).toString();
        Pattern call = Pattern.compile("(?:matches|replace|tokenize)\\s*\\((?:[^'()]|\\([^()]*(?:\\([^()]*\\))?[^()]*\\)|'[^']*')*?,\\s*'((?:[^']|'')*)'");
        try (JarFile jar = new JarFile(cli)) {
            for (var entry : Collections.list(jar.entries())) {
                if (entry.getName().endsWith(".xslt") || entry.getName().endsWith(".xsl")) {
                    String text = new String(jar.getInputStream(entry).readAllBytes(), StandardCharsets.UTF_8);
                    var m = call.matcher(text.replace("&apos;", "'").replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&#xA;", "\n").replace("&#x9;", "\t").replace("&amp;", "&"));
                    while (m.find()) {
                        patterns.add(m.group(1).replace("''", "'"));
                    }
                }
            }
        }
        add("matches('a','a','')\nmatches('A','^a$','i')\nmatches('a.b','a.b','q')\nmatches('a',' a ','x')\nmatches('b','[a-z-[aeiou]]')\nmatches('e','[a-z-[aeiou]]')\nmatches('a','(')\nmatches('a','a{2,1}')\nmatches('a','a','z')");
        for (String p : new String[] { "^\\d{3}$", "\\d", "\\w", "\\W", "\\s", "\\S", "\\i", "\\c", ".", "^a$", "\\p{L}", "\\p{Lu}", "\\p{N}", "\\p{P}", "^\\p{L}+$", "[^\\d]", "[\\w-]", "a$", "^$", "\\-", "[A-Z]{2}" }) {
            patterns.add(p);
        }
        String[] subjects = { "", " ", "a", "A", "123", "1212", "12.5", "12.50", "-12.505", "1,5", "\u0661\u0662\u0663", "\u00a0", "a b", "a\nb", "a\n", "\r", "\n", "\u00e9", "\u00dfx", "\ud83d\udc9b", "\u20ac", "_", "-", "EUR", "eur", "DE123456789", "DE 123456789", "0088:123", "AB#x", "#AAB#", "#ADU#text",
            "2024-02-29", "20240229", "DE02120300000000202051", "FR7630006000011234567890189", "123456789", "12345678901234", "0:1", "text/xml", "#SKONTO#TAGE=14#PROZENT=2.00#", "#SKONTO#TAGE=14#PROZENT=2.00#\n", "#SKONTO#TAGE=14#PROZENT=2.00#BASISBETRAG=100.00#\r\n", "a@b.de", "a.@b.de", "0123456789012", "+49 30 1234", "https://example.org/a", "S\u00e4\u00dfe",
            "0204:991-12345-12", "991-12345-12", "0123", "\ud835\udfd9", "\u2167", "K\u0308", "\u212a", "\u017f", "1.0.0", "380", "urn:cen.eu:en16931:2017" };
        for (String p : patterns) {
            for (String s : subjects) {
                expressions.add("matches(" + quoted(s) + "," + quoted(p) + ")");
            }
        }
        for (String s : subjects) {
            for (String f : new String[] { "normalize-space(%s)", "upper-case(%s)", "lower-case(%s)", "string-to-codepoints(%s)", "tokenize(%s)", "replace(%s,'\\s+','_')", "replace(%s,'[^0-9]','')", "tokenize(%s,'\\r?\\n')", "matches(%s,'^e','i')", "matches(%s,'[k-s]','i')", "matches(%s,'a$','m')" }) {
                expressions.add(f.formatted(quoted(s)));
            }
        }

        Processor processor = new Processor(false);
        processor.setConfigurationProperty(Feature.SUPPRESS_XPATH_WARNINGS, true);
        XPathCompiler compiler = processor.newXPathCompiler();
        compiler.setLanguageVersion("3.1");
        compiler.declareNamespace("p", "urn:p");
        XdmNode document = processor.newDocumentBuilder().build(new StreamSource(new StringReader(DOCUMENT)));
        try (Writer out = Files.newBufferedWriter(Path.of(args[0], "expressions.tsv"))) {
            for (String expression : expressions) {
                StringBuilder answer = new StringBuilder();
                try {
                    XPathSelector selector = compiler.compile(expression).load();
                    selector.setContextItem(document);
                    for (XdmItem item : selector.evaluate()) {
                        answer.append(answer.isEmpty() ? "" : " | ");
                        if (item instanceof XdmAtomicValue atomic) {
                            answer.append(atomic.getPrimitiveTypeName().getLocalName());
                        } else {
                            answer.append("node");
                        }
                        answer.append(' ').append(item.getStringValue());
                    }
                } catch (SaxonApiException | IllegalArgumentException e) {
                    answer = new StringBuilder("error");
                }
                out.write(escaped(expression) + "\t" + escaped(answer.toString()) + "\n");
            }
        }
    }

    static String escaped(String s) {
        return s.replace("\\", "\\\\").replace("\t", "\\t").replace("\n", "\\n").replace("\r", "\\r");
    }
}
