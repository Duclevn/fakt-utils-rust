import com.helger.peppolid.peppol.pidscheme.*;
import com.helger.peppolid.peppol.doctype.*;
import com.helger.peppolid.peppol.process.*;
import com.helger.peppolid.*;
public class Dump {
  static String q(Object o){ if(o==null) return "None"; String s=o.toString(); StringBuilder b=new StringBuilder("\""); for(char c: s.toCharArray()){ if(c=='"'||c=='\\') b.append('\\'); b.append(c);} return b.append('"').toString(); }
  public static void main(String[] a){
    StringBuilder o=new StringBuilder();
    o.append("// Generated from peppol-id 13.4.1 by tools/peppol-codelists/Dump.java. Do not edit.\n\n");
    o.append("/// (ISO 6523 code, scheme ID, scheme name, state, removal date yyyy-mm-dd or empty)\n");
    o.append("pub static PARTICIPANT_SCHEMES: &[(&str, &str, &str, State, &str)] = &[\n");
    for (IPeppolParticipantIdentifierScheme s : PeppolParticipantIdentifierSchemeManager.getAllSchemes())
      o.append("    (").append(q(s.getISO6523Code())).append(", ").append(q(s.getSchemeID())).append(", ").append(q(s.getSchemeName())).append(", State::").append(st(s.getState())).append(", ").append(q(s.getRemovalDate()==null?"":s.getRemovalDate().toString())).append("),\n");
    o.append("];\n\n/// (scheme::value, common name, state, abstract, process IDs as scheme::value)\n");
    o.append("pub static DOCUMENT_TYPES: &[(&str, &str, State, bool, &[&str])] = &[\n");
    for (var e : EPredefinedDocumentTypeIdentifier.values()) {
      boolean abs = e instanceof EPredefinedDocumentTypeIdentifier p && p.isAbstract();
      o.append("    (").append(q(e.getURIEncoded())).append(", ").append(q(e.getCommonName())).append(", State::").append(st(e.getState())).append(", ").append(abs).append(", &[");
      boolean first=true;
      if (e.getAllProcessIDs()!=null) for (IProcessIdentifier p : e.getAllProcessIDs()) { if(!first) o.append(", "); first=false; o.append(q(p.getScheme()+"::"+p.getValue())); }
      o.append("]),\n");
    }
    o.append("];\n\n/// (scheme::value, state)\n");
    o.append("pub static PROCESSES: &[(&str, State)] = &[\n");
    for (var e : PredefinedProcessIdentifierManager.getAllProcessIdentifiers())
      o.append("    (").append(q(e.getURIEncoded())).append(", State::").append(st(e.getState())).append("),\n");
    o.append("];\n");
    System.out.print(o);
  }
  static String st(com.helger.peppolid.codelist.ECodeListItemState s){ return switch(s){ case ACTIVE->"Active"; case DEPRECATED->"Deprecated"; case REMOVED->"Removed"; }; }
}
