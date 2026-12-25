// What JAXB reads the content of an element as, and en16931-basics a date of CII: the tests of helger-phlox (jx.rs) and
// java-compat (cii_date.rs) hold Rust against it.
//
//   java -cp fakt-utils-cli.jar Values.java OUTPUT-FOLDER
import java.util.*; import java.nio.charset.*; import java.nio.file.*;
class Values {
 static StringBuilder out=new StringBuilder();
 static void line(String s){ out.append(s).append('\n'); }
 static String esc(Object o){ if(o==null) return "null"; String s=o.toString(); StringBuilder b=new StringBuilder("["); for(char c:s.toCharArray()) if(c<32||c>126) b.append(String.format("\\u%04x",(int)c)); else b.append(c); return b.append("]").toString(); }
 public static void main(String... a) throws Exception {
  String[] mixed={"12<x/>34.00","12<x/>","<x/>12","12<x/> ","12 <x/>\n","1<!--c-->2","1<?p q?>2","12<x>5</x>34","<x/>","12<x/>ab","ab<x/>12","","  ","12<x/><y/>","<![CDATA[12]]>3","12<x/>&#160;"," 12 "};
  String[] decs={"1","+1","-1","+-1","--1","1.","-.5",".5",".","","1e2","1E-2","\uff11\uff12","\u0661\u0662.\u0665","1\u0662","-\u0663","1,5","0x1","1 2"," 12 ","\u00a012","1_0","000","0.000","1.50","\uff0d1","1\u066b5","1\uff0e5","12f","NaN","1d","\ud835\udfcf\ud835\udfd0"};
  String[] times={"14:55","14:55:21","14:55:21.1234567891Z","14:55:21.123456789Z","14:55:21.1Z","14:55:21+01:00","14:55:21-18:00","14:55:21+18:01","14:55:21+19:00","24:00:00","24:00:00Z","25:00:00","14:55:60","14:55Z","14:55+02:00","1:2:3","14","14:55:21.","14:55:21,5"," 14:55:21 ","14:55:21z","14:55:21+0100","14:55:21+01","14:55:21-00:00","14:55:21+00:30","14:55:21 Z","2026-01-01T14:55:21","T14:55:21","14:55:21.000Z","14:55:21.120","14:55:00","00:00:00Z","14:55:21+01:60","14:55:21.1234567","14:55:21-14:01","14:5:21","14:55:2"};
  String[] dates={"2026-02-28","2026-02-30","2026-02-28Z","2026-02-28+01:00","2026-02-28+18:01","2026-02-28+25:00","2026-02-28+0100","2026-2-8","26-02-28","12026-02-28","+12026-02-28","-2026-02-28","0000-01-01","2026-02-28T10:00:00","2026-02-28T10:00:00Z"," 2026-02-28 ","20260228","2026-02","2026-02-28-05:00","2026-02-28 +01:00","2026-02-28z","2026/02/28","28.02.2026","2026-02-28+01","-12026-02-28","2026-02-29","2024-02-29","2026-13-01","2026-00-10"};
  String[] bools={"true","1","TRUE"," true ","0","yes","","tru","t","true1","\ntrue","false"};
  String[] b64={"QUJD","QUJ","QUI=","QQ==","Q","QUJD=QUJD","QU JD","Q*UJD","QUJDRA","=","QQ=="+"QUJD","QUJDR"};
  for(var s:mixed) both("mixed",s); for(var s:decs) both("dec",s);
  for(var s:times) ubl("time",s,"cbc:IssueTime"); for(var s:dates) ubl("date",s,"cbc:IssueDate");
  for(var s:bools) ubl("bool",s,"bool"); for(var s:b64) ubl("b64",s,"b64"); for (var s:mixed) ubl("mbool",s.replace("12","true").replace("34.00","false"),"bool"); for (var s:mixed) ubl("mdate",s.replace("12","2026-01-01").replace("34.00","2026-02-02"),"cbc:IssueDate");
  Files.writeString(Path.of(a[0],"values.tsv"),out.toString()); out.setLength(0);
  String[] v={"20260102","20260229","20260231","20260430","20260431","20261301","20260100","02012026","31022026","260102","020126","010226","991231","290226","26001","26365","26366","24366","2600","26011","26537","26011","25011","20531","26538","26010","+20260102","120260102","-20260102","20260102 "," 20260102","2026010","2026-01-02",
 "20260102000000+0000","20260102250000+0000","20260102240000+0100","20260203240000+0100","20260203240001+0100","20260102000000+2030","20260102000000+1800","20260102000000+1801","20260102000000-1800","20260102126000+0000","20260102120060+0000","20260231120000+0000","20260102120000Z","20260102120000","20260102120000+00","20260102120000+01:00","20260102120000+0060","20260102120000-0000","20261231240000+0000","120260102120000+0000","+120260102120000+0000","٢٠٢٦٠١٠٢"};
  for (var f:com.helger.en16931.basics.EEN16931DateFormatCode.values()) for (var s:v) {
   var t=f.getID().equals("208")?f.parseDateTime(s):null;
   line(f.getID()+"\t"+s+"\t"+f.parseLocalDate(s)+(t==null?"":" "+t.toLocalTime()+t.getOffset()));
  }
  Files.writeString(Path.of(a[0],"dates.tsv"),out.toString());
  System.exit(0);
 }
 static void both(String k,String s) throws Exception {
  String x="<rsm:CrossIndustryInvoice xmlns:rsm='urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100' xmlns:ram='urn:un:unece:uncefact:data:standard:ReusableAggregateBusinessInformationEntity:100'><rsm:ExchangedDocument><ram:ID>"+s+"</ram:ID><ram:Name>"+s+"</ram:Name></rsm:ExchangedDocument><rsm:SupplyChainTradeTransaction><ram:ApplicableHeaderTradeSettlement><ram:SpecifiedTradeSettlementHeaderMonetarySummation><ram:DuePayableAmount>"+s+"</ram:DuePayableAmount></ram:SpecifiedTradeSettlementHeaderMonetarySummation></ram:ApplicableHeaderTradeSettlement></rsm:SupplyChainTradeTransaction></rsm:CrossIndustryInvoice>";
  var c=new com.helger.cii.d16b.CIID16BCrossIndustryInvoiceTypeMarshaller().setUseSchema(false).read(x.getBytes(StandardCharsets.UTF_8));
  Object amt=null,id=null,name=null; if(c!=null){ var l=c.getSupplyChainTradeTransaction().getApplicableHeaderTradeSettlement().getSpecifiedTradeSettlementHeaderMonetarySummation().getDuePayableAmount(); amt=l.isEmpty()?null:l.get(0).getValue(); id=c.getExchangedDocument().getIDValue(); var n=c.getExchangedDocument().getName(); name=n.isEmpty()?null:n.get(0).getValue(); }
  line("cii."+k+"\t"+esc(s)+"\t"+(amt instanceof java.math.BigDecimal d?d.toPlainString():"null")+"\t"+esc(id)+"\t"+esc(name));
 }
 static void ubl(String k,String s,String tag) throws Exception {
  String in = tag.equals("bool")?"<cbc:CopyIndicator>"+s+"</cbc:CopyIndicator>":tag.equals("b64")?"<cac:AdditionalDocumentReference><cac:Attachment><cbc:EmbeddedDocumentBinaryObject mimeCode='x'>"+s+"</cbc:EmbeddedDocumentBinaryObject></cac:Attachment></cac:AdditionalDocumentReference>":"<"+tag+">"+s+"</"+tag+">";
  String x="<Invoice xmlns='urn:oasis:names:specification:ubl:schema:xsd:Invoice-2' xmlns:cbc='urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2' xmlns:cac='urn:oasis:names:specification:ubl:schema:xsd:CommonAggregateComponents-2'>"+in+"</Invoice>";
  var i=com.helger.ubl21.UBL21Marshaller.invoice().setUseSchema(false).read(x.getBytes(StandardCharsets.UTF_8)); Object r="NODOC";
  if(i!=null) r= tag.equals("bool")?(i.getCopyIndicator()==null?null:i.getCopyIndicator().isValue()):tag.equals("b64")?(i.getAdditionalDocumentReference().get(0).getAttachment().getEmbeddedDocumentBinaryObject().getValue()==null?null:HexFormat.of().formatHex(i.getAdditionalDocumentReference().get(0).getAttachment().getEmbeddedDocumentBinaryObject().getValue())):tag.endsWith("Time")?i.getIssueTimeValue():i.getIssueDateValue();
  line("ubl."+k+"\t"+esc(s)+"\t"+(r==null?"null":r));
 }
}
