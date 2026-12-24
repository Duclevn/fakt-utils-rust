// Writes every VES that phive-rules registers, with its executors, as JSON on standard output.
// Run it against the phive-rules jars and their dependencies; see README.md.
import com.helger.phive.api.executorset.*;
import com.helger.phive.api.executor.*;
import com.helger.phive.xml.source.IValidationSourceXML;
import com.helger.phive.xml.schematron.ValidationExecutorSchematron;
import com.helger.phive.xml.xsd.ValidationExecutorXSD;
import com.helger.phive.en16931.EN16931Validation;
import com.helger.phive.zugferd.ZugferdValidation;
import com.helger.phive.xrechnung.XRechnungValidation;
import com.helger.phive.france.FranceValidation;
import com.helger.phive.peppol.PeppolValidation;

public class DumpRegistry {
  static String q(Object o) { if (o == null) return "null"; String s = o.toString(); return "\"" + s.replace("\\", "\\\\").replace("\"", "\\\"").replace("\n", "\\n") + "\""; }
  public static void main(String[] a) {
    ValidationExecutorSetRegistry<IValidationSourceXML> r = new ValidationExecutorSetRegistry<>();
    EN16931Validation.initEN16931(r);
    ZugferdValidation.initZugferd(r);
    XRechnungValidation.initXRechnung(r);
    FranceValidation.initFrance(r);
    PeppolValidation.initStandard(r);
    StringBuilder sb = new StringBuilder("[\n");
    boolean first = true;
    for (IValidationExecutorSet<IValidationSourceXML> v : r.getAll()) {
      if (!first) sb.append(",\n"); first = false;
      var st = v.getStatus();
      sb.append("{\"id\":").append(q(v.getID().getAsSingleID()))
        .append(",\"name\":").append(q(v.getDisplayName()))
        .append(",\"deprecated\":").append(st != null && st.isDeprecated())
        .append(",\"validFrom\":").append(st != null && st.hasValidFrom() ? q(st.getValidFrom()) : "null")
        .append(",\"validTo\":").append(st != null && st.hasValidTo() ? q(st.getValidTo()) : "null")
        .append(",\"executors\":[");
      boolean f2 = true;
      for (IValidationExecutor<IValidationSourceXML> e : v.getAllExecutors()) {
        if (!f2) sb.append(","); f2 = false;
        var art = e.getValidationArtefact();
        sb.append("{\"type\":").append(q(art.getValidationType().getID()))
          .append(",\"resource\":").append(q(art.getRuleResourcePath()))
          .append(",\"stopOnError\":").append(e.isStopValidationOnError());
        if (e instanceof com.helger.phive.xml.partial.ValidationExecutorPartial p) {
          var ctx = p.getPartialContext();
          if (p.getPrerequisite() != null || ctx.getMinNodeCount() != 1 || ctx.getMaxNodeCount() != 1)
            throw new IllegalArgumentException("Unsupported partial context " + ctx);
          sb.append(",\"partial\":").append(q(ctx.getXPath())).append(",\"bindings\":{");
          var bindings = new java.util.StringJoiner(",");
          ctx.getNamespaceContext().getPrefixToNamespaceURIMap().forEach((prefix, uri) -> {
            if (ctx.getXPath().contains("/" + prefix + ":")) bindings.add(q(prefix)+":"+q(uri));
          });
          sb.append(bindings).append("}");
          e = p.getWrappedExecutor();
        }
        if (e instanceof ValidationExecutorSchematron s) {
          sb.append(",\"prerequisite\":").append(s.getPrerequisite() == null ? "null" : q(s.getPrerequisite().toString()))
            .append(",\"customErrors\":").append(q(s.getAllCustomErrorDetails()))
            .append(",\"params\":").append(q(s.getAllParameters()))
            .append(",\"ns\":").append(q(s.getNamespaceContext()));
        }
        if (e instanceof ValidationExecutorXSD x) {
          sb.append(",\"prerequisite\":").append(x.getPrerequisite() == null ? "null" : q(x.getPrerequisite().toString()))
            .append(",\"str\":").append(q(x.toString()));
        }
        sb.append("}");
      }
      sb.append("]}");
    }
    sb.append("\n]\n");
    System.out.print(sb);
  }
}
