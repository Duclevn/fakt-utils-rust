import org.verapdf.pdfa.validation.profiles.*;
import org.verapdf.pdfa.flavours.PDFAFlavour;
import org.verapdf.pdfa.*;
import java.util.*;
public class RuleOrder2 { public static void main(String[] a) throws Exception {
  org.verapdf.gf.foundry.VeraGreenfieldFoundryProvider.initialise();
  for (String f : a) {
    PDFAValidator v = Foundries.defaultInstance().createValidator(PDFAFlavour.byFlavourId(f), false);
    ValidationProfile p = v.getProfile();
    TreeSet<String> objs = new TreeSet<>();
    for (Rule r : p.getRules()) objs.add(r.getObject());
    for (String o : objs) {
      StringBuilder sb = new StringBuilder(f + " " + o + ":");
      for (Rule r : p.getRulesByObject(o)) sb.append(" " + r.getRuleId().getClause() + "-" + r.getRuleId().getTestNumber());
      System.out.println(sb);
    }
  }
}}
