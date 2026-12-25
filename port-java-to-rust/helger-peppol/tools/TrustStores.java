import com.helger.peppol.security.PeppolTrustStores;
import java.util.Base64;
import java.util.Collections;

/** Prints the certificates of a Peppol SMP trust store, "prod" or "test", as PEM. */
public class TrustStores {
  public static void main(String[] a) throws Exception {
    var store = a[0].equals("prod") ? PeppolTrustStores.Config2025.TRUSTSTORE_SMP_PRODUCTION : PeppolTrustStores.Config2025.TRUSTSTORE_SMP_TEST;
    StringBuilder o = new StringBuilder();
    var aliases = Collections.list(store.aliases());
    Collections.sort(aliases);
    for (String alias : aliases) {
      o.append("-----BEGIN CERTIFICATE-----\n")
       .append(Base64.getMimeEncoder(64, "\n".getBytes()).encodeToString(store.getCertificate(alias).getEncoded()))
       .append("\n-----END CERTIFICATE-----\n");
    }
    System.out.print(o);
  }
}
