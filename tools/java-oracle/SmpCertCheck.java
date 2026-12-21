import com.helger.collection.commons.CommonsHashSet;
import com.helger.security.certificate.CertificateHelper;
import com.helger.security.revocation.RevocationCheckBuilder;
import java.io.ByteArrayInputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.KeyStore;
import java.security.cert.CertificateFactory;
import java.security.cert.X509Certificate;
import java.security.interfaces.ECKey;
import java.security.interfaces.RSAKey;
import java.time.Instant;
import java.util.Date;
import javax.security.auth.x500.X500Principal;

/**
 * Prints what the Java SMP client sees of the fixture certificates: their names and fields, and
 * {@code CertificateHelper.checkCertificate} at a few dates with the fixture CA as trust store,
 * CRLs and OCSP served from http://127.0.0.1:18765 (see the README).
 *
 * <pre>java -cp ".:javadeps/*" SmpCertCheck fixtures/smp &gt; fixtures/smp/cert-checks.txt</pre>
 */
public class SmpCertCheck {
    public static void main(String[] args) throws Exception {
        Path dir = Path.of(args[0]);
        CertificateFactory cf = CertificateFactory.getInstance("X.509");
        X509Certificate ca = (X509Certificate) cf.generateCertificate(Files.newInputStream(dir.resolve("ca.der")));
        KeyStore ks = KeyStore.getInstance("PKCS12");
        ks.load(null, null);
        ks.setCertificateEntry("ca", ca);
        var issuers = new CommonsHashSet<X500Principal>();
        issuers.add(ca.getSubjectX500Principal());
        String[] files = {"ca.der", "smp.der", "revoked.der", "ocsp-only.der", "ocsp-revoked-only.der", "ec.der", "foreign.der"};
        for (String f : files) {
            X509Certificate c = (X509Certificate) cf.generateCertificate(Files.newInputStream(dir.resolve(f)));
            System.out.println("cert|" + f + "|" + details(c));
        }
        String[] dates = {"2024-06-01T00:00:00Z", "2026-06-01T00:00:00Z", "2036-01-01T00:00:00Z"};
        for (String f : files) {
            if (f.equals("ca.der")) continue;
            X509Certificate c = (X509Certificate) cf.generateCertificate(Files.newInputStream(dir.resolve(f)));
            for (String d : dates) {
                var result = CertificateHelper.checkCertificate(issuers, null,
                    new RevocationCheckBuilder().certificate(c).checkDate(Date.from(Instant.parse(d))).validCAs(ks));
                System.out.println("check|" + f + "|" + d + "|" + result.name());
            }
        }
        for (String pem : new String[] {"smp-prod.pem", "smp-test.pem"}) {
            byte[] bytes = Files.readAllBytes(dir.resolve("../../../truststore/" + pem));
            for (var c : cf.generateCertificates(new ByteArrayInputStream(bytes))) {
                System.out.println("cert|" + pem + "|" + details((X509Certificate) c));
            }
        }
    }

    static String details(X509Certificate c) {
        var key = c.getPublicKey();
        int bits = key instanceof RSAKey r ? r.getModulus().bitLength() : key instanceof ECKey e ? e.getParams().getOrder().bitLength() : 0;
        return c.getSubjectX500Principal().getName() + "|" + c.getIssuerX500Principal().getName() + "|"
            + c.getSerialNumber().toString(10) + "|" + c.getSigAlgName() + " (" + c.getSigAlgOID() + ")|" + key.getAlgorithm() + "|" + bits + "|"
            + c.getNotBefore().toInstant() + "|" + c.getNotAfter().toInstant();
    }
}
