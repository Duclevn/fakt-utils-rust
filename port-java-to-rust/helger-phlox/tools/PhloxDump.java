import java.util.*;
import java.math.BigDecimal;
import java.text.NumberFormat;
import com.helger.phlox.api.i18n.DefaultPhloxLabelResolver;
import com.helger.en16931.basics.codelist.*;
import com.helger.en16931.basics.EEN16931DateFormatCode;

public class PhloxDump {
    static String esc(String s) { return s.replace("\\", "\\\\").replace("\"", "\\\"").replace("\n", "\\n"); }
    static Object id(Object e) throws Exception {
        try { return e.getClass().getMethod("getID").invoke(e); } catch (NoSuchMethodException x) { return null; }
    }
    public static void main(String[] a) throws Exception {
        Locale gb = Locale.forLanguageTag(a.length > 1 ? a[1] : "en-GB");
        String what = a[0];
        if (what.equals("codes")) {
            Object[][] lists = {
                {"allowancereason", EEN16931AllowanceReasonCode.class}, {"chargereason", EEN16931ChargeReasonCode.class},
                {"country", EEN16931CountryCode.class}, {"currency", EEN16931CurrencyCode.class},
                {"doctype", EEN16931InvoiceTypeCode.class}, {"eas", EEN16931EASCode.class}, {"icd", EEN16931ICDCode.class},
                {"itemtype", EEN16931ItemTypeCode.class}, {"notesubject", EEN16931TextSubjectCode.class},
                {"paymentmeans", EEN16931PaymentMeansCode.class}, {"referencequalifier", EEN16931ReferenceQualifierCode.class},
                {"vatcategory", EEN16931TaxCategoryCode.class}, {"vatexemption", EEN16931VATEXCode.class},
            };
            for (Object[] l : lists) {
                Class<?> c = (Class<?>) l[1];
                Object[] cs = c.getEnumConstants();
                if (cs == null) { System.err.println("not enum " + c); continue; }
                for (Object e : cs) {
                    Object code = id(e);
                    if (code == null) continue;
                    String label = DefaultPhloxLabelResolver.INSTANCE.getCodeLabel((String) l[0], code.toString(), gb);
                    System.out.println(l[0] + "\t" + code + "\t" + esc(label));
                }
            }
            for (var u : com.helger.codelists.unit.UnitCodes.getAll()) System.out.println("unit\t" + u.getID() + "\t" + esc(DefaultPhloxLabelResolver.INSTANCE.getCodeLabel("unit", u.getID(), gb)));
            for (EEN16931DueDateTypeCode e : EEN16931DueDateTypeCode.values()) {
                System.out.println("duedate\t" + e);
            }
            for (String c : new String[]{"3","35","432","1","2","29","5","72","0"}) {
                System.out.println("vatpointdate\t" + c + "\t" + esc(DefaultPhloxLabelResolver.INSTANCE.getCodeLabel("vatpointdate", c, gb)));
                System.out.println("cii2ubl\t" + c + "\t" + EN16931CodeLists.mapDueDateTypeCodeCIIToUBL(c));
            }
            for (EEN16931InvoiceTypeCode e : EEN16931InvoiceTypeCode.values())
                System.out.println("role\t" + e.getID() + "\t" + e.getRole());
            for (int i = 1; i <= 100; i++) if (EN16931CodeLists.isPaymentMeansCodeDirectDebit(String.valueOf(i)))
                System.out.println("dd\t" + i);
            for (String s : new String[]{"ZZZ"," 59","59 "}) if (EN16931CodeLists.isPaymentMeansCodeDirectDebit(s)) System.out.println("dd\t'" + s + "'");
        } else if (what.equals("currency")) {
            for (Currency c : Currency.getAvailableCurrencies()) {
                NumberFormat f = NumberFormat.getCurrencyInstance(gb);
                f.setCurrency(c);
                System.out.println(c.getCurrencyCode() + "\t" + c.getDefaultFractionDigits() + "\t" + f.format(new BigDecimal("-1234.5")) + "\t" + c.getSymbol(gb));
            }
            NumberFormat f = NumberFormat.getCurrencyInstance(gb);
            System.out.println("DEFAULT\t" + f.getCurrency() + "\t" + f.format(new BigDecimal("1234.5")));
        } else if (what.equals("labels")) {
            ResourceBundle b = ResourceBundle.getBundle("phlox-labels", gb, ResourceBundle.Control.getNoFallbackControl(ResourceBundle.Control.FORMAT_PROPERTIES));
            List<String> keys = new ArrayList<>(b.keySet()); Collections.sort(keys);
            for (String k : keys) System.out.println(esc(k) + "\t" + esc(b.getString(k)));
        } else if (what.equals("formats")) {
            for (var st : java.time.format.FormatStyle.values()) for (int m = 1; m <= 12; m++) for (int d : new int[]{5, 14 + m})
                System.out.println("date\t" + st + "\t" + m + "\t" + d + "\t" + com.helger.phlox.api.i18n.PhloxFormat.date(java.time.LocalDate.of(2018, m, d), gb, new com.helger.phlox.api.PhloxFormatOptions().setDateStyle(st)));
            for (String c : new String[]{"EUR","GBP","USD","JPY","KWD","CHF","PLN","SEK","XXX","EURO","XAU"}) for (String v : new String[]{"0","-0.004","1","-1","12.3","999.999","1000","-1234.5","12345.678","1234567.8912345","-1000000"})
                System.out.println("amount\t" + c + "\t" + v + "\t" + com.helger.phlox.api.i18n.PhloxFormat.amount(new BigDecimal(v), c, gb, new com.helger.phlox.api.PhloxFormatOptions()));
            for (String v : new String[]{"0","20","5.5","-7.7","19.6125","1000","12345.5"})
                System.out.println("percent\t" + v + "\t" + com.helger.phlox.api.i18n.PhloxFormat.percent(new BigDecimal(v), gb, new com.helger.phlox.api.PhloxFormatOptions()));
        } else if (what.equals("dates")) {
            String[] fmts = {"2","3","4","101","102","103","105","208","610","616"};
            String[] vals = {"20180305","20180230","2018035","180305","050318","030518","05032018","1803","18101","1801","181015","20180305101530+0100","20180305101530Z","20180305101530+01:00"," 20180305","2018-03-05","201803","20181","+20180305","00000101","99991231","20180231","20180229","20160229","20181301","20180300"};
            for (String fm : fmts) for (String v : vals) {
                EEN16931DateFormatCode c = EEN16931DateFormatCode.getFromIDOrDefault(fm);
                String r = c == null ? "NOFMT" : String.valueOf(c.parseLocalDate(v));
                String t = c == null ? "" : String.valueOf(c.parseDateTime(v) == null ? null : c.parseDateTime(v).toOffsetTime());
                System.out.println(fm + "\t" + v + "\t" + r + "\t" + t);
            }
        }
    }
}
