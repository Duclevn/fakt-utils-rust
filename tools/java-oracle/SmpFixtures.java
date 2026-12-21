import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.math.BigInteger;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.KeyPair;
import java.security.KeyPairGenerator;
import java.security.KeyStore;
import java.security.PrivateKey;
import java.security.SecureRandom;
import java.security.cert.X509Certificate;
import java.security.spec.ECGenParameterSpec;
import java.time.Instant;
import java.util.ArrayList;
import java.util.Date;
import java.util.List;
import javax.xml.crypto.dsig.CanonicalizationMethod;
import javax.xml.crypto.dsig.DigestMethod;
import javax.xml.crypto.dsig.Reference;
import javax.xml.crypto.dsig.SignedInfo;
import javax.xml.crypto.dsig.Transform;
import javax.xml.crypto.dsig.XMLSignature;
import javax.xml.crypto.dsig.XMLSignatureFactory;
import javax.xml.crypto.dsig.dom.DOMSignContext;
import javax.xml.crypto.dsig.keyinfo.KeyInfo;
import javax.xml.crypto.dsig.keyinfo.KeyInfoFactory;
import javax.xml.crypto.dsig.keyinfo.X509Data;
import javax.xml.crypto.dsig.spec.C14NMethodParameterSpec;
import javax.xml.crypto.dsig.spec.ExcC14NParameterSpec;
import javax.xml.crypto.dsig.spec.TransformParameterSpec;
import javax.xml.parsers.DocumentBuilderFactory;
import javax.xml.transform.TransformerFactory;
import javax.xml.transform.dom.DOMSource;
import javax.xml.transform.stream.StreamResult;
import org.bouncycastle.asn1.ASN1ObjectIdentifier;
import org.bouncycastle.asn1.x500.X500Name;
import org.bouncycastle.asn1.x509.AccessDescription;
import org.bouncycastle.asn1.x509.AuthorityInformationAccess;
import org.bouncycastle.asn1.x509.BasicConstraints;
import org.bouncycastle.asn1.x509.CRLDistPoint;
import org.bouncycastle.asn1.x509.CRLReason;
import org.bouncycastle.asn1.x509.DistributionPoint;
import org.bouncycastle.asn1.x509.DistributionPointName;
import org.bouncycastle.asn1.x509.Extension;
import org.bouncycastle.asn1.x509.GeneralName;
import org.bouncycastle.asn1.x509.GeneralNames;
import org.bouncycastle.asn1.x509.KeyUsage;
import org.bouncycastle.cert.X509CertificateHolder;
import org.bouncycastle.cert.X509v2CRLBuilder;
import org.bouncycastle.cert.X509v3CertificateBuilder;
import org.bouncycastle.cert.jcajce.JcaX509CertificateConverter;
import org.bouncycastle.cert.jcajce.JcaX509v3CertificateBuilder;
import org.bouncycastle.cert.ocsp.BasicOCSPResp;
import org.bouncycastle.cert.ocsp.BasicOCSPRespBuilder;
import org.bouncycastle.cert.ocsp.CertificateID;
import org.bouncycastle.cert.ocsp.CertificateStatus;
import org.bouncycastle.cert.ocsp.OCSPResp;
import org.bouncycastle.cert.ocsp.OCSPRespBuilder;
import org.bouncycastle.cert.ocsp.RespID;
import org.bouncycastle.cert.ocsp.RevokedStatus;
import org.bouncycastle.operator.ContentSigner;
import org.bouncycastle.operator.jcajce.JcaContentSignerBuilder;
import org.bouncycastle.operator.jcajce.JcaDigestCalculatorProviderBuilder;
import org.w3c.dom.Document;
import org.w3c.dom.Element;

/**
 * Writes the fixtures of the Rust SMP client tests: a test PKI (CA, SMP signing certificates, a CRL
 * and OCSP answers) and signed SMP answers in several canonicalizations, and checks each signed
 * answer with the JDK's XMLDSig provider, as {@code SMPHttpResponseHandlerSigned.checkSignature}
 * does (secure validation, the certificate's public key), into {@code expected.txt}.
 *
 * <pre>
 * javac -cp "javadeps/*" SmpFixtures.java
 * java -cp ".:javadeps/*" SmpFixtures port-java-to-rust/helger-peppol/tests/fixtures/smp
 * </pre>
 */
public class SmpFixtures {
    static final Date NOT_BEFORE = Date.from(Instant.parse("2025-01-01T00:00:00Z"));
    static final Date NOT_AFTER = Date.from(Instant.parse("2035-01-01T00:00:00Z"));
    static final String SMP = "http://busdox.org/serviceMetadata/publishing/1.0/";
    static final String IDS = "http://busdox.org/transport/identifiers/1.0/";
    static final String WSA = "http://www.w3.org/2005/08/addressing";
    static final String RSA_SHA256 = "http://www.w3.org/2001/04/xmldsig-more#rsa-sha256";
    static final String CRL_URL = "http://127.0.0.1:18765/ca.crl";
    static final String OCSP_GOOD = "http://127.0.0.1:18765/ocsp-good";
    static final String OCSP_REVOKED = "http://127.0.0.1:18765/ocsp-revoked";
    static Path out;
    static final StringBuilder expected = new StringBuilder();

    public static void main(String[] args) throws Exception {
        out = Path.of(args[0]);
        Files.createDirectories(out);
        SecureRandom random = SecureRandom.getInstance("SHA1PRNG");
        random.setSeed(20261221L);
        KeyPairGenerator rsa = KeyPairGenerator.getInstance("RSA");
        rsa.initialize(2048, random);
        KeyPair caKeys = rsa.generateKeyPair();
        KeyPair smpKeys = rsa.generateKeyPair();
        KeyPair otherKeys = rsa.generateKeyPair();
        KeyPairGenerator ec = KeyPairGenerator.getInstance("EC");
        ec.initialize(new ECGenParameterSpec("secp256r1"), random);
        KeyPair ecKeys = ec.generateKeyPair();

        X500Name caName = new X500Name("CN=Fakt Test SMP CA, O=Fakt Test, C=BE");
        X509Certificate ca = cert(caName, caName, BigInteger.valueOf(1), caKeys, caKeys.getPrivate(), true, null, null);
        X509Certificate smp = cert(caName, new X500Name("CN=SMP Fakt Test, OU=Peppol, O=Fakt Test\\, Ltd, C=VN"),
            BigInteger.valueOf(0x1001), smpKeys, caKeys.getPrivate(), false, CRL_URL, OCSP_GOOD);
        X509Certificate revoked = cert(caName, new X500Name("CN=Revoked SMP, O=Fakt Test, C=VN"),
            BigInteger.valueOf(0x1002), otherKeys, caKeys.getPrivate(), false, CRL_URL, null);
        X509Certificate ocspOnly = cert(caName, new X500Name("CN=OCSP SMP, O=Fakt Test, C=VN"),
            new BigInteger("123456789012345678901234567890"), otherKeys, caKeys.getPrivate(), false, null, OCSP_GOOD);
        X509Certificate ocspRevoked = cert(caName, new X500Name("CN=OCSP Revoked SMP, O=Fakt Test, C=VN"),
            BigInteger.valueOf(0x1004), otherKeys, caKeys.getPrivate(), false, null, OCSP_REVOKED);
        X509Certificate ecCert = cert(caName, new X500Name("CN=EC SMP, O=Fakt Test, C=VN"),
            BigInteger.valueOf(0x1003), ecKeys, caKeys.getPrivate(), false, CRL_URL, null);
        X500Name otherCaName = new X500Name("CN=Other CA, O=Elsewhere, C=FR");
        X509Certificate foreign = cert(otherCaName, new X500Name("CN=Foreign SMP, C=FR"),
            BigInteger.valueOf(7), otherKeys, otherKeys.getPrivate(), false, null, null);

        write("ca.der", ca.getEncoded());
        write("smp.der", smp.getEncoded());
        write("revoked.der", revoked.getEncoded());
        write("ocsp-only.der", ocspOnly.getEncoded());
        write("ec.der", ecCert.getEncoded());
        write("ocsp-revoked-only.der", ocspRevoked.getEncoded());
        write("foreign.der", foreign.getEncoded());

        X509v2CRLBuilder crl = new X509v2CRLBuilder(caName, Date.from(Instant.parse("2026-01-01T00:00:00Z")));
        crl.setNextUpdate(Date.from(Instant.parse("2030-01-01T00:00:00Z")));
        crl.addCRLEntry(BigInteger.valueOf(0x1002), Date.from(Instant.parse("2026-02-01T00:00:00Z")), CRLReason.keyCompromise);
        write("ca.crl", crl.build(signer(caKeys.getPrivate())).getEncoded());

        X509CertificateHolder caHolder = new X509CertificateHolder(ca.getEncoded());
        var digests = new JcaDigestCalculatorProviderBuilder().build();
        for (String status : new String[] {"good", "revoked"}) {
            BigInteger serial = status.equals("good") ? ocspOnly.getSerialNumber() : ocspRevoked.getSerialNumber();
            CertificateID id = new CertificateID(digests.get(CertificateID.HASH_SHA1), caHolder, serial);
            BasicOCSPRespBuilder b = new BasicOCSPRespBuilder(new RespID(caHolder.getSubject()));
            CertificateStatus s = status.equals("good") ? CertificateStatus.GOOD
                : new RevokedStatus(Date.from(Instant.parse("2026-03-01T00:00:00Z")), CRLReason.keyCompromise);
            b.addResponse(id, s, Date.from(Instant.parse("2026-01-01T00:00:00Z")), Date.from(Instant.parse("2030-01-01T00:00:00Z")));
            BasicOCSPResp basic = b.build(signer(caKeys.getPrivate()), null, Date.from(Instant.parse("2026-01-01T00:00:00Z")));
            write("ocsp-" + status + ".der", new OCSPRespBuilder().build(OCSPRespBuilder.SUCCESSFUL, basic).getEncoded());
        }

        String metadata = metadataXml();
        sign("metadata-inclusive.xml", metadata, CanonicalizationMethod.INCLUSIVE, null, smp, smpKeys.getPrivate(), RSA_SHA256, "");
        sign("metadata-inclusive-comments.xml", metadata, CanonicalizationMethod.INCLUSIVE_WITH_COMMENTS, null, smp, smpKeys.getPrivate(), RSA_SHA256, "ds");
        sign("metadata-exclusive.xml", metadata, CanonicalizationMethod.EXCLUSIVE, null, smp, smpKeys.getPrivate(), "http://www.w3.org/2001/04/xmldsig-more#rsa-sha512", "ds");
        sign("metadata-exclusive-prefixes.xml", metadata, CanonicalizationMethod.EXCLUSIVE, List.of("ids", "#default"), smp, smpKeys.getPrivate(), "http://www.w3.org/2001/04/xmldsig-more#rsa-sha256", "");
        sign("metadata-c14n11.xml", metadata, "http://www.w3.org/2006/12/xml-c14n11", null, smp, smpKeys.getPrivate(), "http://www.w3.org/2001/04/xmldsig-more#rsa-sha256", "dsig");
        sign("metadata-ecdsa.xml", metadata, CanonicalizationMethod.INCLUSIVE, null, ecCert, ecKeys.getPrivate(), "http://www.w3.org/2001/04/xmldsig-more#ecdsa-sha256", "");
        sign("metadata-pss.xml", metadata, CanonicalizationMethod.EXCLUSIVE, null, smp, smpKeys.getPrivate(), "http://www.w3.org/2007/05/xmldsig-more#sha256-rsa-MGF1", "");
        sign("metadata-rsa-sha1.xml", metadata, CanonicalizationMethod.INCLUSIVE, null, smp, smpKeys.getPrivate(), "http://www.w3.org/2000/09/xmldsig#rsa-sha1", "");
        sign("metadata-revoked-signer.xml", metadata, CanonicalizationMethod.INCLUSIVE, null, revoked, otherKeys.getPrivate(), RSA_SHA256, "");
        sign("metadata-ocsp-signer.xml", metadata, CanonicalizationMethod.INCLUSIVE, null, ocspOnly, otherKeys.getPrivate(), RSA_SHA256, "");
        sign("metadata-foreign-signer.xml", metadata, CanonicalizationMethod.INCLUSIVE, null, foreign, otherKeys.getPrivate(), RSA_SHA256, "");
        sign("redirect.xml", redirectXml(), CanonicalizationMethod.INCLUSIVE, null, smp, smpKeys.getPrivate(), RSA_SHA256, "");
        sign("metadata-wrong-key.xml", metadata, CanonicalizationMethod.INCLUSIVE, null, smp, otherKeys.getPrivate(), RSA_SHA256, "");

        // Answers changed after signing: the content, and the signature value.
        String signed = Files.readString(out.resolve("metadata-inclusive.xml"));
        writeChecked("metadata-tampered.xml", signed.replace("https://ap.example.test/as4", "https://evil.example.test/as4"), ca);
        String value = signed.replaceAll("(?s).*<SignatureValue>(.{8}).*", "$1");
        writeChecked("metadata-bad-value.xml", signed.replaceFirst("<SignatureValue>" + java.util.regex.Pattern.quote(value),
            "<SignatureValue>" + (value.charAt(0) == 'A' ? "B" : "A") + value.substring(1)), ca);
        writeChecked("metadata-reformatted.xml", signed.replace("<ProcessList>", "<ProcessList >"), ca);
        writeChecked("metadata-comment-added.xml", signed.replace("<ProcessList>", "<!-- added --><ProcessList>"), ca);

        Files.writeString(out.resolve("expected.txt"), expected.toString());
    }

    static void write(String name, byte[] bytes) throws Exception {
        Files.write(out.resolve(name), bytes);
    }

    static ContentSigner signer(PrivateKey key) throws Exception {
        return new JcaContentSignerBuilder("SHA256withRSA").build(key);
    }

    static X509Certificate cert(X500Name issuer, X500Name subject, BigInteger serial, KeyPair keys, PrivateKey issuerKey,
        boolean ca, String crl, String ocsp) throws Exception {
        X509v3CertificateBuilder b = new JcaX509v3CertificateBuilder(issuer, serial, NOT_BEFORE, NOT_AFTER, subject, keys.getPublic());
        b.addExtension(Extension.basicConstraints, true, new BasicConstraints(ca));
        b.addExtension(Extension.keyUsage, true, new KeyUsage(ca ? KeyUsage.keyCertSign | KeyUsage.cRLSign : KeyUsage.digitalSignature));
        if (crl != null) {
            GeneralNames names = new GeneralNames(new GeneralName(GeneralName.uniformResourceIdentifier, crl));
            b.addExtension(Extension.cRLDistributionPoints, false,
                new CRLDistPoint(new DistributionPoint[] {new DistributionPoint(new DistributionPointName(names), null, null)}));
        }
        if (ocsp != null) {
            b.addExtension(Extension.authorityInfoAccess, false, new AuthorityInformationAccess(
                new AccessDescription(AccessDescription.id_ad_ocsp, new GeneralName(GeneralName.uniformResourceIdentifier, ocsp))));
        }
        return new JcaX509CertificateConverter().getCertificate(b.build(signer(issuerKey)));
    }

    static String metadataXml() {
        return "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n"
            + "<!-- an SMP answer -->\n"
            + "<SignedServiceMetadata xmlns=\"" + SMP + "\" xmlns:ids=\"" + IDS + "\" xmlns:wsa=\"" + WSA + "\" xmlns:unused=\"urn:unused\">\n"
            + "  <ServiceMetadata>\n"
            + "    <ServiceInformation>\n"
            + "      <ids:ParticipantIdentifier scheme=\"iso6523-actorid-upis\">0088:5790000000001</ids:ParticipantIdentifier>\n"
            + "      <ids:DocumentIdentifier scheme=\"busdox-docid-qns\">urn:oasis:names:specification:ubl:schema:xsd:Invoice-2::Invoice##urn:cen.eu:en16931:2017#compliant#urn:fdc:peppol.eu:2017:poacc:billing:3.0::2.1</ids:DocumentIdentifier>\n"
            + "      <ProcessList>\n"
            + "        <Process>\n"
            + "          <ids:ProcessIdentifier scheme=\"cenbii-procid-ubl\">urn:fdc:peppol.eu:2017:poacc:billing:01:1.0</ids:ProcessIdentifier>\n"
            + "          <ServiceEndpointList>\n"
            + "            <Endpoint transportProfile=\"peppol-transport-as4-v2_0\">\n"
            + "              <wsa:EndpointReference><wsa:Address>https://ap.example.test/as4</wsa:Address></wsa:EndpointReference>\n"
            + "              <RequireBusinessLevelSignature>false</RequireBusinessLevelSignature>\n"
            + "              <ServiceActivationDate>2025-01-01T00:00:00Z</ServiceActivationDate>\n"
            + "              <ServiceExpirationDate>2030-01-01T00:00:00+02:00</ServiceExpirationDate>\n"
            + "              <Certificate>CERT</Certificate>\n"
            + "              <ServiceDescription>Test &amp; demo &lt;AP&gt; \"quoted\" \u00e9t\u00e9\r\n with\ttab</ServiceDescription>\n"
            + "              <TechnicalContactUrl>mailto:ops@example.test</TechnicalContactUrl>\n"
            + "              <TechnicalInformationUrl>https://example.test/info</TechnicalInformationUrl>\n"
            + "            </Endpoint>\n"
            + "          </ServiceEndpointList>\n"
            + "        </Process>\n"
            + "      </ProcessList>\n"
            + "    </ServiceInformation>\n"
            + "  </ServiceMetadata>\n"
            + "</SignedServiceMetadata>\n";
    }

    static String redirectXml() {
        return "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n"
            + "<SignedServiceMetadata xmlns=\"" + SMP + "\">"
            + "<ServiceMetadata><Redirect href=\"http://other-smp.example.test/iso6523-actorid-upis%3A%3A0088%3A5790000000001/services/x\">"
            + "<CertificateUID>CN=SMP Fakt Test,OU=Peppol,O=Fakt Test\\, Ltd,C=VN</CertificateUID></Redirect></ServiceMetadata>"
            + "</SignedServiceMetadata>";
    }

    static void sign(String name, String xml, String c14n, List<String> prefixes, X509Certificate cert, PrivateKey key,
        String signatureMethod, String dsPrefix) throws Exception {
        xml = xml.replace("CERT", java.util.Base64.getEncoder().encodeToString(cert.getEncoded()));
        DocumentBuilderFactory dbf = DocumentBuilderFactory.newInstance();
        dbf.setNamespaceAware(true);
        Document doc = dbf.newDocumentBuilder().parse(new ByteArrayInputStream(xml.getBytes(StandardCharsets.UTF_8)));
        XMLSignatureFactory fac = XMLSignatureFactory.getInstance("DOM");
        List<Transform> transforms = new ArrayList<>();
        transforms.add(fac.newTransform(Transform.ENVELOPED, (TransformParameterSpec) null));
        C14NMethodParameterSpec spec = prefixes == null ? null : new ExcC14NParameterSpec(prefixes);
        transforms.add(fac.newTransform(c14n, (TransformParameterSpec) spec));
        Reference ref = fac.newReference("", fac.newDigestMethod(DigestMethod.SHA256, null), transforms, null, null);
        SignedInfo si = fac.newSignedInfo(fac.newCanonicalizationMethod(c14n, spec), fac.newSignatureMethod(signatureMethod, null), List.of(ref));
        KeyInfoFactory kif = fac.getKeyInfoFactory();
        X509Data data = kif.newX509Data(List.of(cert.getSubjectX500Principal().getName(), cert));
        KeyInfo ki = kif.newKeyInfo(List.of(data));
        DOMSignContext ctx = new DOMSignContext(key, doc.getDocumentElement());
        if (!dsPrefix.isEmpty()) {
            ctx.setDefaultNamespacePrefix(dsPrefix);
        }
        fac.newXMLSignature(si, ki).sign(ctx);
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        TransformerFactory.newInstance().newTransformer().transform(new DOMSource(doc), new StreamResult(bytes));
        writeChecked(name, bytes.toString(StandardCharsets.UTF_8), null);
    }

    /** Writes a signed answer and records what the JDK's check says of it. */
    static void writeChecked(String name, String xml, X509Certificate unused) throws Exception {
        Files.writeString(out.resolve(name), xml);
        DocumentBuilderFactory dbf = DocumentBuilderFactory.newInstance();
        dbf.setNamespaceAware(true);
        Document doc = dbf.newDocumentBuilder().parse(new ByteArrayInputStream(xml.getBytes(StandardCharsets.UTF_8)));
        String result;
        try {
            var list = doc.getElementsByTagNameNS(XMLSignature.XMLNS, "Signature");
            XMLSignatureFactory fac = XMLSignatureFactory.getInstance("DOM");
            boolean ok = true;
            for (int i = 0; i < list.getLength(); i++) {
                var ctx = new javax.xml.crypto.dsig.dom.DOMValidateContext(new CertKeySelector(), list.item(i));
                ctx.setProperty("org.jcp.xml.dsig.secureValidation", Boolean.TRUE);
                ok &= fac.unmarshalXMLSignature(ctx).validate(ctx);
            }
            result = ok ? "valid" : "invalid";
        } catch (Exception e) {
            result = "error";
        }
        expected.append(name).append('|').append(result).append('\n');
    }

    /** The first X509Certificate's key, with TrustStoreBasedX509KeySelector.algorithmEquals. */
    static final class CertKeySelector extends javax.xml.crypto.KeySelector {
        @Override
        public javax.xml.crypto.KeySelectorResult select(javax.xml.crypto.dsig.keyinfo.KeyInfo keyInfo, Purpose purpose,
            javax.xml.crypto.AlgorithmMethod method, javax.xml.crypto.XMLCryptoContext context) throws javax.xml.crypto.KeySelectorException {
            for (Object s : keyInfo.getContent()) {
                if (s instanceof X509Data data) {
                    for (Object o : data.getContent()) {
                        if (o instanceof X509Certificate c && com.helger.smpclient.security.TrustStoreBasedX509KeySelector
                            .algorithmEquals(method.getAlgorithm(), c.getPublicKey().getAlgorithm())) {
                            return () -> c.getPublicKey();
                        }
                    }
                }
            }
            throw new javax.xml.crypto.KeySelectorException("No public key found!");
        }
    }
}
