import com.helger.collection.commons.CommonsHashSet;
import com.helger.datetime.web.PDTWebDateHelper;
import com.helger.dns.naptr.NaptrResolver;
import com.helger.security.certificate.CertificateHelper;
import com.helger.security.certificate.ECertificateCheckResult;
import com.helger.security.revocation.RevocationCheckBuilder;
import com.sun.net.httpserver.HttpServer;
import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.math.BigInteger;
import java.net.InetSocketAddress;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.KeyPair;
import java.security.KeyPairGenerator;
import java.security.KeyStore;
import java.security.SecureRandom;
import java.security.cert.CertPathBuilder;
import java.security.cert.CertStore;
import java.security.cert.CollectionCertStoreParameters;
import java.security.cert.PKIXBuilderParameters;
import java.security.cert.PKIXRevocationChecker;
import java.security.cert.TrustAnchor;
import java.security.cert.X509CertSelector;
import java.security.cert.X509Certificate;
import java.time.Instant;
import java.util.ArrayList;
import java.util.Base64;
import java.util.Date;
import java.util.EnumSet;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.TreeMap;
import javax.security.auth.x500.X500Principal;
import javax.xml.crypto.dom.DOMStructure;
import javax.xml.crypto.dsig.CanonicalizationMethod;
import javax.xml.crypto.dsig.Transform;
import javax.xml.crypto.dsig.XMLSignature;
import javax.xml.crypto.dsig.XMLSignatureFactory;
import javax.xml.crypto.dsig.dom.DOMSignContext;
import javax.xml.crypto.dsig.keyinfo.X509Data;
import javax.xml.crypto.dsig.spec.C14NMethodParameterSpec;
import javax.xml.crypto.dsig.spec.TransformParameterSpec;
import javax.xml.parsers.DocumentBuilderFactory;
import javax.xml.transform.TransformerFactory;
import javax.xml.transform.dom.DOMSource;
import javax.xml.transform.stream.StreamResult;
import org.bouncycastle.asn1.ASN1ObjectIdentifier;
import org.bouncycastle.asn1.DERNull;
import org.bouncycastle.asn1.DEROctetString;
import org.bouncycastle.asn1.oiw.OIWObjectIdentifiers;
import org.bouncycastle.asn1.x500.X500Name;
import org.bouncycastle.asn1.x509.*;
import org.bouncycastle.cert.X509CertificateHolder;
import org.bouncycastle.cert.X509v2CRLBuilder;
import org.bouncycastle.cert.X509v3CertificateBuilder;
import org.bouncycastle.cert.jcajce.JcaX509CertificateConverter;
import org.bouncycastle.cert.jcajce.JcaX509ExtensionUtils;
import org.bouncycastle.cert.jcajce.JcaX509v3CertificateBuilder;
import org.bouncycastle.cert.ocsp.*;
import org.bouncycastle.operator.jcajce.JcaContentSignerBuilder;
import org.bouncycastle.operator.jcajce.JcaDigestCalculatorProviderBuilder;
import org.w3c.dom.Document;
import org.w3c.dom.Element;
import org.xbill.DNS.NAPTRRecord;
import org.xbill.DNS.Name;

/**
 * Certificates, CRLs and OCSP answers that tell apart what the JDK's revocation check and one that is nearly like
 * it say; signed SMP answers likewise; dates and NAPTR rules. Writes the files and, as {@code expected.tsv}, what
 * Java makes of each.
 *
 * <pre>java -cp "fakt-utils-cli-2.5.1.jar;bcpkix.jar;bcprov.jar;bcutil.jar" SmpCases.java
 *   port-java-to-rust/helger-peppol/tests/fixtures/smp-cases</pre>
 */
public class SmpCases {
    /** The JDK checks an OCSP answer it asked for against the clock, whatever date the check is for. */
    static final Instant NOW = Instant.now().truncatedTo(java.time.temporal.ChronoUnit.MINUTES);
    static final String HOST = "http://127.0.0.1:18765/";
    static final X500Name CA = new X500Name("CN=Case CA, O=Fakt Test, C=BE");
    static final ASN1ObjectIdentifier ODD = new ASN1ObjectIdentifier("1.2.3.4.5");
    static final Map<String, byte[]> served = new TreeMap<>();
    static final StringBuilder expected = new StringBuilder();
    static KeyPair caKeys, otherKeys, leafKeys, interKeys, responderKeys, smallKeys;
    static X509Certificate ca, inter;
    static Path out;
    static long serial = 100;
    static JcaX509ExtensionUtils ids;

    interface Edit<T> { void apply(T t) throws Exception; }

    static Date at(long minutes) { return Date.from(NOW.plusSeconds(minutes * 60)); }

    static final long YEAR = 525_600;

    public static void main(String[] args) throws Exception {
        out = Path.of(args[0]);
        Files.createDirectories(out);
        SecureRandom random = SecureRandom.getInstance("SHA1PRNG");
        random.setSeed(20261225L);
        KeyPairGenerator rsa = KeyPairGenerator.getInstance("RSA");
        rsa.initialize(2048, random);
        caKeys = rsa.generateKeyPair();
        otherKeys = rsa.generateKeyPair();
        leafKeys = rsa.generateKeyPair();
        interKeys = rsa.generateKeyPair();
        responderKeys = rsa.generateKeyPair();
        rsa.initialize(1024, random);
        smallKeys = rsa.generateKeyPair();
        ids = new JcaX509ExtensionUtils();
        ca = cert(CA, CA, caKeys, caKeys, b -> {
            b.addExtension(Extension.basicConstraints, true, new BasicConstraints(true));
            b.addExtension(Extension.keyUsage, true, new KeyUsage(KeyUsage.keyCertSign | KeyUsage.cRLSign));
            b.addExtension(Extension.subjectKeyIdentifier, false, ids.createSubjectKeyIdentifier(caKeys.getPublic()));
        });
        Files.write(out.resolve("ca.der"), ca.getEncoded());
        HttpServer server = HttpServer.create(new InetSocketAddress("127.0.0.1", 18765), 0);
        server.createContext("/", x -> {
            String path = x.getRequestURI().getRawPath().substring(1);
            int slash = path.indexOf('/');
            byte[] body = served.get(slash < 0 ? path : path.substring(0, slash));
            x.sendResponseHeaders(body == null ? 404 : 200, body == null ? -1 : body.length);
            if (body != null) x.getResponseBody().write(body);
            x.close();
        });
        server.start();
        try {
    expected.append("now\t").append(NOW.getEpochSecond()).append('\n');
            crls();
            ocsps();
            tls();
            signatures();
        } finally {
            server.stop(0);
        }
        dates();
        naptrs();
        for (var e : served.entrySet()) Files.write(out.resolve(e.getKey()), e.getValue());
        Files.writeString(out.resolve("expected.tsv"), expected.toString());
    }

    // --- certificates

    static X509Certificate cert(X500Name issuer, X500Name subject, KeyPair keys, KeyPair issuerKeys, Edit<X509v3CertificateBuilder> edit) throws Exception {
        return cert(issuer, subject, keys, issuerKeys, at(-YEAR), at(5 * YEAR), edit);
    }

    static X509Certificate cert(X500Name issuer, X500Name subject, KeyPair keys, KeyPair issuerKeys, Date from, Date to, Edit<X509v3CertificateBuilder> edit) throws Exception {
        var b = new JcaX509v3CertificateBuilder(issuer, BigInteger.valueOf(serial++), from, to, subject, keys.getPublic());
        edit.apply(b);
        return new JcaX509CertificateConverter().getCertificate(b.build(new JcaContentSignerBuilder("SHA256withRSA").build(issuerKeys.getPrivate())));
    }

    static DistributionPointName uri(String... names) {
        GeneralName[] all = new GeneralName[names.length];
        for (int i = 0; i < names.length; i++) all[i] = new GeneralName(GeneralName.uniformResourceIdentifier, names[i]);
        return new DistributionPointName(new GeneralNames(all));
    }

    static DistributionPoint point(String name) { return new DistributionPoint(uri(HOST + name), null, null); }

    static Edit<X509v3CertificateBuilder> leaf(String ocsp, DistributionPoint... points) {
        return b -> {
            b.addExtension(Extension.basicConstraints, true, new BasicConstraints(false));
            b.addExtension(Extension.authorityKeyIdentifier, false, ids.createAuthorityKeyIdentifier(caKeys.getPublic()));
            if (points.length > 0) b.addExtension(Extension.cRLDistributionPoints, false, new CRLDistPoint(points));
            if (ocsp != null) b.addExtension(Extension.authorityInfoAccess, false, new AuthorityInformationAccess(
                new AccessDescription(AccessDescription.id_ad_ocsp, new GeneralName(GeneralName.uniformResourceIdentifier, HOST + ocsp))));
        };
    }

    static X500Name subject(String name) { return new X500Name("CN=" + name + ", O=Fakt Test, C=VN"); }

    static byte[] crl(String algorithm, KeyPair keys, X500Name issuer, long from, Long to, Edit<X509v2CRLBuilder> edit) throws Exception {
        var b = new X509v2CRLBuilder(issuer, at(from));
        if (to != null) b.setNextUpdate(at(to));
        edit.apply(b);
        return b.build(new JcaContentSignerBuilder(algorithm).build(keys.getPrivate())).getEncoded();
    }

    static byte[] crl(Edit<X509v2CRLBuilder> edit) throws Exception { return crl("SHA256withRSA", caKeys, CA, -1000, 1000L, edit); }

    /** What the SMP client says of a signing certificate. */
    static void smp(String name, X509Certificate c) throws Exception {
        KeyStore ks = KeyStore.getInstance("PKCS12");
        ks.load(null, null);
        ks.setCertificateEntry("ca", ca);
        var issuers = new CommonsHashSet<X500Principal>();
        issuers.add(ca.getSubjectX500Principal());
        Files.write(out.resolve(name + ".der"), c.getEncoded());
        var result = CertificateHelper.checkCertificate(issuers, null, new RevocationCheckBuilder().certificate(c).checkDate(at(0)).validCAs(ks));
        expected.append("smp\t").append(name).append('\t').append(result == ECertificateCheckResult.VALID ? "good" : "refused").append('\n');
    }

    // --- CRLs

    static IssuingDistributionPoint idp(DistributionPointName name, boolean user, boolean ca, ReasonFlags reasons, boolean indirect, boolean attributes) {
        return new IssuingDistributionPoint(name, user, ca, reasons, indirect, attributes);
    }

    static void crlCase(String name, byte[] crl) throws Exception {
        served.put(name + ".crl", crl);
        smp(name, cert(CA, subject(name), leafKeys, caKeys, leaf(null, point(name + ".crl"))));
    }

    static Edit<X509v2CRLBuilder> with(IssuingDistributionPoint p) { return b -> b.addExtension(Extension.issuingDistributionPoint, true, p); }

    static void crls() throws Exception {
        int some = ReasonFlags.keyCompromise | ReasonFlags.cACompromise;
        int rest = 0x80FF & ~some;
        crlCase("crl-plain", crl(b -> {}));
        crlCase("crl-revoked", crl(b -> b.addCRLEntry(BigInteger.valueOf(serial), at(-10), 1)));
        crlCase("crl-revoked-later", crl(b -> b.addCRLEntry(BigInteger.valueOf(serial), at(10), 1)));
        crlCase("crl-revoked-now", crl(b -> b.addCRLEntry(BigInteger.valueOf(serial), at(0), 1)));
        crlCase("crl-other-revoked", crl(b -> b.addCRLEntry(BigInteger.valueOf(serial + 1000), at(-10), 1)));
        crlCase("crl-some-reasons", crl(with(idp(null, false, false, new ReasonFlags(some), false, false))));
        crlCase("crl-all-reasons", crl(with(idp(null, false, false, new ReasonFlags(0x80FF), false, false))));
        crlCase("crl-user-certs", crl(with(idp(null, true, false, null, false, false))));
        crlCase("crl-ca-certs", crl(with(idp(null, false, true, null, false, false))));
        crlCase("crl-attribute-certs", crl(with(idp(null, false, false, null, false, true))));
        crlCase("crl-indirect", crl(with(idp(null, false, false, null, true, false))));
        crlCase("crl-same-name", crl(with(idp(uri(HOST + "elsewhere.crl", HOST + "crl-same-name.crl"), false, false, null, false, false))));
        crlCase("crl-same-name-any-case", crl(with(idp(uri("HTTP://127.0.0.1:18765/crl-same-name-any-case.crl"), false, false, null, false, false))));
        crlCase("crl-other-name", crl(with(idp(uri(HOST + "elsewhere.crl"), false, false, null, false, false))));
        crlCase("crl-no-next", crl("SHA256withRSA", caKeys, CA, -1000, null, b -> {}));
        crlCase("crl-just-over", crl("SHA256withRSA", caKeys, CA, -1000, -10L, b -> {}));
        crlCase("crl-over", crl("SHA256withRSA", caKeys, CA, -1000, -20L, b -> {}));
        crlCase("crl-just-ahead", crl("SHA256withRSA", caKeys, CA, 10, 1000L, b -> {}));
        crlCase("crl-ahead", crl("SHA256withRSA", caKeys, CA, 20, 1000L, b -> {}));
        crlCase("crl-number", crl(b -> b.addExtension(Extension.cRLNumber, false, new CRLNumber(BigInteger.ONE))));
        crlCase("crl-critical-number", crl(b -> b.addExtension(Extension.cRLNumber, true, new CRLNumber(BigInteger.ONE))));
        crlCase("crl-delta", crl(b -> b.addExtension(Extension.deltaCRLIndicator, true, new CRLNumber(BigInteger.ONE))));
        crlCase("crl-critical-odd", crl(b -> b.addExtension(ODD, true, DERNull.INSTANCE)));
        Extensions odd = new Extensions(new Extension(ODD, true, new DEROctetString(DERNull.INSTANCE)));
        crlCase("crl-entry-odd", crl(b -> b.addCRLEntry(BigInteger.valueOf(serial), at(-10), odd)));
        crlCase("crl-entry-odd-other", crl(b -> b.addCRLEntry(BigInteger.valueOf(serial + 1000), at(-10), odd)));
        crlCase("crl-same-key-id", crl(b -> b.addExtension(Extension.authorityKeyIdentifier, false, ids.createAuthorityKeyIdentifier(caKeys.getPublic()))));
        crlCase("crl-other-key-id", crl(b -> b.addExtension(Extension.authorityKeyIdentifier, false, ids.createAuthorityKeyIdentifier(otherKeys.getPublic()))));
        crlCase("crl-wrong-key", crl("SHA256withRSA", otherKeys, CA, -1000, 1000L, b -> {}));
        crlCase("crl-other-issuer", crl("SHA256withRSA", caKeys, subject("Other"), -1000, 1000L, b -> {}));
        crlCase("crl-sha224", crl("SHA224withRSA", caKeys, CA, -1000, 1000L, b -> {}));
        crlCase("crl-sha1", crl("SHA1withRSA", caKeys, CA, -1000, 1000L, b -> {}));
        crlCase("crl-sha384", crl("SHA384withRSA", caKeys, CA, -1000, 1000L, b -> {}));
        crlCase("crl-md5", crl("MD5withRSA", caKeys, CA, -1000, 1000L, b -> {}));
        crlCase("crl-pem", ("-----BEGIN X509 CRL-----\n" + Base64.getMimeEncoder().encodeToString(crl(b -> {})) + "\n-----END X509 CRL-----\n").getBytes());
        crlCase("crl-garbage", "<html>not here</html>".getBytes());

        // Points of the certificate.
        served.put("point.crl", crl(b -> {}));
        served.put("some.crl", crl(with(idp(uri(HOST + "some.crl"), false, false, new ReasonFlags(some), false, false))));
        served.put("rest.crl", crl(with(idp(uri(HOST + "rest.crl"), false, false, new ReasonFlags(rest), false, false))));
        served.put("revoked.crl", crl(b -> b.addCRLEntry(BigInteger.valueOf(serial + 2), at(-10), 1)));
        smp("point-two-halves", cert(CA, subject("a"), leafKeys, caKeys, leaf(null, point("some.crl"), point("rest.crl"))));
        smp("point-one-half", cert(CA, subject("a"), leafKeys, caKeys, leaf(null, point("some.crl"), point("missing.crl"))));
        smp("point-second-revoked", cert(CA, subject("a"), leafKeys, caKeys, leaf(null, point("some.crl"), point("revoked.crl"))));
        smp("point-missing-first", cert(CA, subject("a"), leafKeys, caKeys, leaf(null, point("missing.crl"), point("point.crl"))));
        smp("point-reasons", cert(CA, subject("a"), leafKeys, caKeys, leaf(null, new DistributionPoint(uri(HOST + "point.crl"), new ReasonFlags(some), null))));
        smp("point-reasons-all", cert(CA, subject("a"), leafKeys, caKeys, leaf(null, new DistributionPoint(uri(HOST + "point.crl"), new ReasonFlags(0x80FF), null))));
        smp("point-crl-issuer", cert(CA, subject("a"), leafKeys, caKeys, leaf(null, new DistributionPoint(uri(HOST + "point.crl"), null, new GeneralNames(new GeneralName(CA))))));
        smp("point-directory-too", cert(CA, subject("a"), leafKeys, caKeys, leaf(null, new DistributionPoint(new DistributionPointName(new GeneralNames(
            new GeneralName[] {new GeneralName(CA), new GeneralName(GeneralName.uniformResourceIdentifier, HOST + "point.crl")})), null, null))));
        smp("point-none", cert(CA, subject("a"), leafKeys, caKeys, leaf(null)));
        smp("point-wrong-signer", cert(CA, subject("a"), leafKeys, otherKeys, leaf(null, point("point.crl"))));
        smp("point-critical-odd", cert(CA, subject("a"), leafKeys, caKeys, b -> { leaf(null, point("point.crl")).apply(b); b.addExtension(ODD, true, DERNull.INSTANCE); }));
    }

    // --- OCSP

    static CertificateID id(X509Certificate c, X509Certificate issuer) throws Exception {
        return new CertificateID(new JcaDigestCalculatorProviderBuilder().build().get(CertificateID.HASH_SHA1), new X509CertificateHolder(issuer.getEncoded()), c.getSerialNumber());
    }

    record Answer(BasicOCSPRespBuilder builder, X509Certificate cert, CertificateID id) {}

    static RespID byName(X500Name name) { return new RespID(name); }

    static void ocsp(String name, RespID responder, KeyPair keys, X509Certificate[] chain, Edit<Answer> edit) throws Exception {
        X509Certificate c = cert(CA, subject(name), leafKeys, caKeys, leaf(name + ".ocsp"));
        served.put(name + ".ocsp", answer(c, ca, responder, keys, chain, edit));
        smp(name, c);
    }

    static byte[] answer(X509Certificate c, X509Certificate issuer, RespID responder, KeyPair keys, X509Certificate[] chain, Edit<Answer> edit) throws Exception {
        var b = new BasicOCSPRespBuilder(responder);
        edit.apply(new Answer(b, c, id(c, issuer)));
        X509CertificateHolder[] holders = new X509CertificateHolder[chain.length];
        for (int i = 0; i < chain.length; i++) holders[i] = new X509CertificateHolder(chain[i].getEncoded());
        return new OCSPRespBuilder().build(OCSPRespBuilder.SUCCESSFUL, b.build(new JcaContentSignerBuilder("SHA256withRSA").build(keys.getPrivate()), holders, at(-1))).getEncoded();
    }

    static Edit<Answer> says(CertificateStatus status, long from, Long to) { return a -> a.builder.addResponse(a.id, status, at(from), to == null ? null : at(to)); }

    static final Edit<Answer> GOOD = says(CertificateStatus.GOOD, -1000, 1000L);

    static X509Certificate responder(long from, long to, KeyPair signer, boolean purpose) throws Exception {
        return cert(CA, subject("Responder"), responderKeys, signer, at(from), at(to), b -> {
            if (purpose) b.addExtension(Extension.extendedKeyUsage, true, new ExtendedKeyUsage(KeyPurposeId.id_kp_OCSPSigning));
            b.addExtension(Extension.subjectKeyIdentifier, false, ids.createSubjectKeyIdentifier(responderKeys.getPublic()));
        });
    }

    static void ocsps() throws Exception {
        X509Certificate[] none = {};
        RespID byCa = byName(CA), byResponder = byName(subject("Responder"));
        X509Certificate good = responder(-1000, 1000, caKeys, true);
        ocsp("ocsp-good", byCa, caKeys, none, GOOD);
        ocsp("ocsp-ca-sent", byCa, caKeys, new X509Certificate[] {ca}, GOOD);
        ocsp("ocsp-unknown", byCa, caKeys, none, says(new UnknownStatus(), -1000, 1000L));
        ocsp("ocsp-revoked", byCa, caKeys, none, says(new RevokedStatus(at(-10), 1), -1000, 1000L));
        ocsp("ocsp-revoked-later", byCa, caKeys, none, says(new RevokedStatus(at(10), 1), -1000, 1000L));
        ocsp("ocsp-just-over", byCa, caKeys, none, says(CertificateStatus.GOOD, -1000, -10L));
        ocsp("ocsp-over", byCa, caKeys, none, says(CertificateStatus.GOOD, -1000, -20L));
        ocsp("ocsp-no-next", byCa, caKeys, none, says(CertificateStatus.GOOD, -10, null));
        ocsp("ocsp-no-next-old", byCa, caKeys, none, says(CertificateStatus.GOOD, -20, null));
        ocsp("ocsp-ahead", byCa, caKeys, none, says(CertificateStatus.GOOD, 20, 1000L));
        ocsp("ocsp-delegated", byResponder, responderKeys, new X509Certificate[] {good}, GOOD);
        ocsp("ocsp-delegated-not-sent", byResponder, responderKeys, none, GOOD);
        ocsp("ocsp-delegated-expired", byResponder, responderKeys, new X509Certificate[] {responder(-1000, -5, caKeys, true)}, GOOD);
        ocsp("ocsp-delegated-ahead", byResponder, responderKeys, new X509Certificate[] {responder(5, 1000, caKeys, true)}, GOOD);
        ocsp("ocsp-delegated-no-purpose", byResponder, responderKeys, new X509Certificate[] {responder(-1000, 1000, caKeys, false)}, GOOD);
        ocsp("ocsp-delegated-wrong-signer", byResponder, responderKeys, new X509Certificate[] {responder(-1000, 1000, otherKeys, true)}, GOOD);
        ocsp("ocsp-delegated-second", byResponder, responderKeys, new X509Certificate[] {responder(-1000, -5, caKeys, true), good}, GOOD);
        ocsp("ocsp-delegated-after-other", byResponder, responderKeys, new X509Certificate[] {ca, good}, GOOD);
        ocsp("ocsp-by-key", new RespID(new org.bouncycastle.asn1.ocsp.ResponderID(new DEROctetString(ids.createSubjectKeyIdentifier(responderKeys.getPublic()).getKeyIdentifier()))),
            responderKeys, new X509Certificate[] {good}, GOOD);
        ocsp("ocsp-by-ca-key", new RespID(new org.bouncycastle.asn1.ocsp.ResponderID(new DEROctetString(ids.createSubjectKeyIdentifier(caKeys.getPublic()).getKeyIdentifier()))),
            caKeys, none, GOOD);
        ocsp("ocsp-wrong-key", byCa, otherKeys, none, GOOD);
        ocsp("ocsp-other-old", byCa, caKeys, none, a -> { GOOD.apply(a); a.builder.addResponse(id(ca, ca), CertificateStatus.GOOD, at(-1000), at(-900)); });
        ocsp("ocsp-other-only", byCa, caKeys, none, a -> a.builder.addResponse(id(ca, ca), CertificateStatus.GOOD, at(-1000), at(1000)));
        ocsp("ocsp-two-answers", byCa, caKeys, none, a -> { GOOD.apply(a); says(new RevokedStatus(at(-10), 1), -1000, 1000L).apply(a); });
        ocsp("ocsp-critical-odd", byCa, caKeys, none, a -> { GOOD.apply(a); a.builder.setResponseExtensions(new Extensions(new Extension(ODD, true, new DEROctetString(DERNull.INSTANCE)))); });
        ocsp("ocsp-single-critical-odd", byCa, caKeys, none, a -> a.builder.addResponse(a.id, CertificateStatus.GOOD, at(-1000), at(1000), new Extensions(new Extension(ODD, true, new DEROctetString(DERNull.INSTANCE)))));
        ocsp("ocsp-hash-without-null", byCa, caKeys, none, a -> {
            var id = a.id.toASN1Primitive();
            var bare = new org.bouncycastle.asn1.ocsp.CertID(new AlgorithmIdentifier(OIWObjectIdentifiers.idSHA1), id.getIssuerNameHash(), id.getIssuerKeyHash(), id.getSerialNumber());
            a.builder.addResponse(new CertificateID(bare), CertificateStatus.GOOD, at(-1000), at(1000));
        });
        ocsp("ocsp-sha256-id", byCa, caKeys, none, a -> a.builder.addResponse(new CertificateID(new JcaDigestCalculatorProviderBuilder().build().get(
            new AlgorithmIdentifier(new ASN1ObjectIdentifier("2.16.840.1.101.3.4.2.1"))), new X509CertificateHolder(ca.getEncoded()), a.cert.getSerialNumber()), CertificateStatus.GOOD, at(-1000), at(1000)));
        X509Certificate later = cert(CA, subject("later"), leafKeys, caKeys, leaf("later.ocsp"));
        served.put("later.ocsp", new OCSPRespBuilder().build(OCSPRespBuilder.TRY_LATER, null).getEncoded());
        smp("ocsp-try-later", later);

        // A CRL that does not count, and an OCSP answer that does.
        X509Certificate both = cert(CA, subject("both"), leafKeys, caKeys, leaf("both.ocsp", point("some.crl")));
        served.put("both.ocsp", answer(both, ca, byCa, caKeys, none, GOOD));
        smp("ocsp-after-crl", both);
        X509Certificate first = cert(CA, subject("first"), leafKeys, caKeys, leaf("first.ocsp", point("point.crl")));
        served.put("first.ocsp", answer(first, ca, byCa, caKeys, none, says(new RevokedStatus(at(-10), 1), -1000, 1000L)));
        smp("ocsp-not-asked", first);
    }

    // --- TLS: HttpClientFactory.createRevocationSSLContext

    static X509Certificate inter(int usage, String ocsp, DistributionPoint... points) throws Exception {
        return cert(CA, subject("Intermediate"), interKeys, caKeys, b -> {
            b.addExtension(Extension.basicConstraints, true, new BasicConstraints(true));
            if (usage != 0) b.addExtension(Extension.keyUsage, true, new KeyUsage(usage));
            if (points.length > 0) b.addExtension(Extension.cRLDistributionPoints, false, new CRLDistPoint(points));
        });
    }

    static X509Certificate server(String name, String ocsp, DistributionPoint... points) throws Exception {
        return cert(subject("Intermediate"), subject(name), leafKeys, interKeys, b -> {
            b.addExtension(Extension.basicConstraints, true, new BasicConstraints(false));
            if (points.length > 0) b.addExtension(Extension.cRLDistributionPoints, false, new CRLDistPoint(points));
            if (ocsp != null) b.addExtension(Extension.authorityInfoAccess, false, new AuthorityInformationAccess(
                new AccessDescription(AccessDescription.id_ad_ocsp, new GeneralName(GeneralName.uniformResourceIdentifier, HOST + ocsp))));
        });
    }

    static void tlsCase(String name, X509Certificate server, X509Certificate above, byte[] stapled) throws Exception {
        Files.write(out.resolve(name + ".der"), server.getEncoded());
        Files.write(out.resolve(name + "-above.der"), above.getEncoded());
        if (stapled != null) Files.write(out.resolve(name + "-stapled.der"), stapled);
        CertPathBuilder builder = CertPathBuilder.getInstance("PKIX");
        PKIXRevocationChecker checker = (PKIXRevocationChecker) builder.getRevocationChecker();
        checker.setOptions(EnumSet.of(PKIXRevocationChecker.Option.PREFER_CRLS));
        if (stapled != null) checker.setOcspResponses(Map.of(server, stapled));
        X509CertSelector target = new X509CertSelector();
        target.setCertificate(server);
        PKIXBuilderParameters params = new PKIXBuilderParameters(Set.of(new TrustAnchor(ca, null)), target);
        params.addCertStore(CertStore.getInstance("Collection", new CollectionCertStoreParameters(List.of(server, above))));
        params.addCertPathChecker(checker);
        params.setDate(at(0));
        String result;
        try {
            builder.build(params);
            result = "good";
        } catch (Exception e) {
            result = "refused";
        }
        expected.append("tls\t").append(name).append('\t').append(result).append('\n');
    }

    static void tls() throws Exception {
        int both = KeyUsage.keyCertSign | KeyUsage.cRLSign;
        X500Name name = subject("Intermediate");
        served.put("inter.crl", crl("SHA256withRSA", interKeys, name, -1000, 1000L, b -> {}));
        inter = inter(both, null, point("point.crl"));
        tlsCase("tls-good", server("a", null, point("inter.crl")), inter, null);
        tlsCase("tls-server-unknown", server("a", null), inter, null);
        tlsCase("tls-server-crl-missing", server("a", null, point("missing.crl")), inter, null);
        served.put("tls-revoked.crl", crl("SHA256withRSA", interKeys, name, -1000, 1000L, b -> b.addCRLEntry(BigInteger.valueOf(serial), at(-10), 1)));
        tlsCase("tls-server-revoked", server("a", null, point("tls-revoked.crl")), inter, null);
        tlsCase("tls-above-unknown", server("a", null, point("inter.crl")), inter(both, null), null);
        served.put("above-revoked.crl", crl(b -> b.addCRLEntry(BigInteger.valueOf(serial + 1), at(-10), 1)));
        tlsCase("tls-above-revoked", server("a", null, point("inter.crl")), inter(both, null, point("above-revoked.crl")), null);
        tlsCase("tls-above-signs-no-crl", server("a", null, point("inter.crl")), inter(KeyUsage.keyCertSign, null, point("point.crl")), null);
        tlsCase("tls-above-no-usage", server("a", null, point("inter.crl")), inter(0, null, point("point.crl")), null);
        X509Certificate[] none = {};
        X509Certificate c = server("a", "tls.ocsp");
        served.put("tls.ocsp", answer(c, inter, byName(name), interKeys, none, GOOD));
        tlsCase("tls-ocsp", c, inter, null);
        byte[] old = answer(c, inter, byName(name), interKeys, none, says(CertificateStatus.GOOD, -1000, -900L));
        tlsCase("tls-stapled-old", c, inter, old);
        X509Certificate d = server("a", null);
        tlsCase("tls-stapled", d, inter, answer(d, inter, byName(name), interKeys, none, GOOD));
        // With two points, one of them for some reasons only, each point sees its own list only.
        tlsCase("tls-crl-of-other-point", server("a", null, new DistributionPoint(uri(HOST + "missing.crl"), null, null),
            new DistributionPoint(uri(HOST + "inter.crl"), new ReasonFlags(ReasonFlags.keyCompromise), null)), inter, null);
    }

    // --- XML signatures

    static final String XML = "<a xmlns=\"urn:a\" id=\"whole\"><b Id=\"part\">text</b><c ID=\"third\"/></a>";
    static final String MORE = "http://www.w3.org/2001/04/xmldsig-more#", ENC = "http://www.w3.org/2001/04/xmlenc#", MGF = "http://www.w3.org/2007/05/xmldsig-more#";

    interface Shape { String apply(String xml) throws Exception; }

    static void sign(String name, KeyPair keys, String method, String digest, String uri, boolean object, Shape shape) throws Exception {
        X509Certificate c = cert(CA, subject(name), keys, caKeys, b -> {});
        DocumentBuilderFactory dbf = DocumentBuilderFactory.newInstance();
        dbf.setNamespaceAware(true);
        Document doc = dbf.newDocumentBuilder().parse(new ByteArrayInputStream(XML.getBytes(StandardCharsets.UTF_8)));
        for (String[] of : new String[][] {{"a", "id"}, {"b", "Id"}, {"c", "ID"}}) ((Element) doc.getElementsByTagNameNS("urn:a", of[0]).item(0)).setIdAttribute(of[1], true);
        XMLSignatureFactory fac = XMLSignatureFactory.getInstance("DOM");
        List<Transform> transforms = new ArrayList<>();
        if (!object) transforms.add(fac.newTransform(Transform.ENVELOPED, (TransformParameterSpec) null));
        transforms.add(fac.newTransform(CanonicalizationMethod.EXCLUSIVE, (TransformParameterSpec) null));
        var ref = fac.newReference(uri, fac.newDigestMethod(digest, null), transforms, null, null);
        var si = fac.newSignedInfo(fac.newCanonicalizationMethod(CanonicalizationMethod.EXCLUSIVE, (C14NMethodParameterSpec) null), fac.newSignatureMethod(method, null), List.of(ref));
        var kif = fac.getKeyInfoFactory();
        Element inside = doc.createElementNS("urn:a", "d");
        inside.setAttributeNS("http://www.w3.org/2000/xmlns/", "xmlns", "urn:a");
        var objects = object ? List.of(fac.newXMLObject(List.of(new DOMStructure(inside)), "object", null, null)) : null;
        DOMSignContext ctx = new DOMSignContext(keys.getPrivate(), doc.getDocumentElement());
        fac.newXMLSignature(si, kif.newKeyInfo(List.of(kif.newX509Data(List.of(c)))), objects, "signature", null).sign(ctx);
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        TransformerFactory.newInstance().newTransformer().transform(new DOMSource(doc), new StreamResult(bytes));
        check(name, shape.apply(bytes.toString(StandardCharsets.UTF_8)));
    }

    static void check(String name, String xml) throws Exception {
        Files.writeString(out.resolve(name + ".xml"), xml);
        DocumentBuilderFactory dbf = DocumentBuilderFactory.newInstance();
        dbf.setNamespaceAware(true);
        Document doc = dbf.newDocumentBuilder().parse(new ByteArrayInputStream(xml.getBytes(StandardCharsets.UTF_8)));
        String result;
        try {
            result = com.helger.smpclient.httpclient.SMPHttpResponseHandlerSigned.checkSignature(doc, new Selector(), true).isSuccess() ? "good" : "refused";
        } catch (Exception e) {
            result = "refused";
        }
        expected.append("xml\t").append(name).append('\t').append(result).append('\n');
    }

    /** TrustStoreBasedX509KeySelector without the certificate check. */
    static final class Selector extends javax.xml.crypto.KeySelector {
        @Override
        public javax.xml.crypto.KeySelectorResult select(javax.xml.crypto.dsig.keyinfo.KeyInfo keyInfo, Purpose purpose,
            javax.xml.crypto.AlgorithmMethod method, javax.xml.crypto.XMLCryptoContext context) throws javax.xml.crypto.KeySelectorException {
            for (Object s : keyInfo.getContent())
                if (s instanceof X509Data data)
                    for (Object o : data.getContent())
                        if (o instanceof X509Certificate c && com.helger.smpclient.security.TrustStoreBasedX509KeySelector.algorithmEquals(method.getAlgorithm(), c.getPublicKey().getAlgorithm()))
                            return () -> c.getPublicKey();
            throw new javax.xml.crypto.KeySelectorException("No public key found!");
        }
    }

    static void signatures() throws Exception {
        Shape as = x -> x;
        for (KeyPair keys : List.of(leafKeys, smallKeys)) {
            String size = keys == smallKeys ? "small-" : "";
            for (String hash : List.of("224", "256", "384", "512")) {
                String digest = (hash.equals("224") || hash.equals("384") ? MORE : ENC) + "sha" + hash;
                sign("xml-" + size + "rsa" + hash, keys, MORE + "rsa-sha" + hash, digest, "", false, as);
                if (keys != smallKeys || !hash.equals("512")) sign("xml-" + size + "pss" + hash, keys, MGF + "sha" + hash + "-rsa-MGF1", digest, "", false, as);
            }
        }
        String rsa = MORE + "rsa-sha256", sha = ENC + "sha256";
        sign("xml-rsa224-changed", leafKeys, MORE + "rsa-sha224", MORE + "sha224", "", false, x -> x.replace("text", "test"));
        sign("xml-rsa224-bad-value", leafKeys, MORE + "rsa-sha224", MORE + "sha224", "", false, x -> x.replaceFirst("(<SignatureValue>.{20}).", "$1" + "/"));
        sign("xml-pss224-bad-value", leafKeys, MGF + "sha224-rsa-MGF1", MORE + "sha224", "", false, x -> x.replaceFirst("(<SignatureValue>.{20}).", "$1" + "/"));
        // Windows takes names that differ in capitals only for the same file.
        sign("xml-ref-id-small", leafKeys, rsa, sha, "#whole", false, as);
        sign("xml-ref-id-mixed", leafKeys, rsa, sha, "#part", false, as);
        sign("xml-ref-id-capitals", leafKeys, rsa, sha, "#third", false, as);
        sign("xml-ref-object", leafKeys, rsa, sha, "#object", true, as);
        sign("xml-ref-object-twin", leafKeys, rsa, sha, "#object", true, x -> x.replace("<c ID=\"third\"/>", "<c Id=\"object\"/>"));
        sign("xml-ref-xpointer", leafKeys, rsa, sha, "#xpointer(id('object'))", true, as);
        sign("xml-ref-twice", leafKeys, rsa, sha, "#object", true, x -> x.replaceFirst("</Signature>", "<Object Id=\"object\"/></Signature>"));
        sign("xml-same-ids", leafKeys, rsa, sha, "#object", true, x -> x.replace("<c ID=\"third\"/>", "<c ID=\"object\" id=\"object\"/>"));
        String xml2 = "<X509Certificate>AA==</X509Certificate></X509Data>";
        sign("xml-bad-second-certificate", leafKeys, rsa, sha, "", false, x -> x.replace("</X509Data>", xml2));
        sign("xml-bad-crl", leafKeys, rsa, sha, "", false, x -> x.replace("</X509Data>", "<X509CRL>AA==</X509CRL></X509Data>"));
        sign("xml-comments-in-values", leafKeys, rsa, sha, "", false, x -> x.replaceFirst("(<SignatureValue>.{8})", "$1<!-- c -->").replaceFirst("(<X509Certificate>.{8})", "$1<!-- c -->"));
        sign("xml-comment-in-digest", leafKeys, rsa, sha, "", false, x -> x.replaceFirst("(<DigestValue>.{8})", "$1<!-- c -->"));
    }

    // --- dates and NAPTR

    static void dates() {
        for (String text : List.of("2025-01-01T00:00:00Z", "2025-01-01T00:00:00", "2025-01-01T12:34:56.789+07:00", "2025-01-01T00:00:00-00:00", "2025-01-01T00:00:00+14:00",
            "2025-01-01T00:00:00+18:00", "2025-01-01T00:00:00+18:01", "2025-01-01T24:00:00Z", "2025-01-01T23:59:60Z", "2025-02-29T00:00:00Z", "2024-02-29T00:00:00Z", "2025-04-31T00:00:00Z",
            "9999-12-31T23:59:59Z", "10000-01-01T00:00:00Z", "+10000-01-01T00:00:00Z", "12025-01-01T00:00:00Z", "-0001-01-01T00:00:00Z", "0001-01-01T00:00:00Z", "0000-01-01T00:00:00Z",
            "2025-01-01T00:00:00.123456789Z", "2025-01-01T00:00:00.1234567890Z", "2025-01-01T00:00:00.1Z", "2025-01-01T00:00Z", "2025-01-01T00:00", "2025-01-01t00:00:00z", " 2025-01-01T00:00:00Z ",
            "2025-01-01T00:00:00+0700", "2025-01-01T00:00:00+07", "2025-01-01T00:00:00+07:30:15", "2025-01-01", "2025-1-1T00:00:00Z", "2025-01-01T0:00:00Z", "", "x", "1969-12-31T23:59:59.5Z",
            "2025-01-01T00:00:00Z<!-- c -->", "+2025-01-01T00:00:00Z", "2025-13-01T00:00:00Z", "2025-01-01T00:60:00Z")) {
            var date = PDTWebDateHelper.getXMLOffsetDateTimeFromXSD(text.trim());
            String result = date == null ? "none" : date.toLocalDateTime().toEpochSecond(java.time.ZoneOffset.UTC) + " " + date.getNano() + " "
                + (date.hasOffset() ? date.getOffset().getTotalSeconds() : "local");
            expected.append("date\t").append(text).append('\t').append(result).append('\n');
        }
    }

    static void naptrs() {
        String domain = "abc.iso6523.example.eu";
        for (String rule : List.of("!^.*$!https://smp.example/!", "!^.*$!https://smp.example/$1!", "!^(.*)$!https://smp.example/$1!", "!^(.*)$!https://smp.example/$12!", "!^(.*)$!https://smp.example/$0!",
            "!^(a)(b)(c)(\\.)(i)(s)(o)(6)(5)(2)(.*)$!https://$11/$1!", "!^(.*)$!https://smp.example/$!", "!^(.*)$!https://smp.example/$x!", "!^(?<n>a.*)$!https://smp.example/${n}!", "!^(.*)$!https://smp.example/${n}!",
            "!^(.*)$!https://smp.example/\\$1!", "!^(.*)$!https://smp.example/\\!", "!^(x)?.*$!https://smp.example/$1!", "!^ABC.*$!https://smp.example/!i", "!^ABC.*$!https://smp.example/!", "!^ABC.*$!https://smp.example/!I",
            "!.*!https://smp.example/!", "!^(.*$!https://smp.example/!", "!^.*$!https://smp.example/", "!^.*$", "/^.*$/x/", "!^abc!https://smp.example/!", "!^(\\w+)\\..*$!https://$1.example/!")) {
            expected.append("naptr\t").append(rule).append('\t').append(NaptrResolver.getAppliedNAPTRRegEx(rule, domain)).append('\n');
        }
    }
}
