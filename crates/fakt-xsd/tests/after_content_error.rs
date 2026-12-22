//! After a content-model error, Xerces still checks each later child against the declaration of that
//! name in the same content model (XSDFACM.findMatchingDecl), so a local element's own content errors
//! are reported too. A Factur-X PDF with an incomplete CII invoice gets two XSD errors in the Java app.

const SCHEMA: &str = r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" targetNamespace="urn:t" xmlns="urn:t" elementFormDefault="qualified">
  <xs:element name="Root">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="Line" type="xs:string"/>
        <xs:element name="Agreement" type="xs:string"/>
        <xs:element name="Settlement">
          <xs:complexType>
            <xs:sequence>
              <xs:element name="Currency" type="xs:string"/>
              <xs:element name="Tax" type="xs:string"/>
            </xs:sequence>
          </xs:complexType>
        </xs:element>
      </xs:sequence>
    </xs:complexType>
  </xs:element>
</xs:schema>"#;

#[test]
fn checks_local_children_after_a_content_error() {
    let set = fakt_xsd::SchemaSet::from_sources(&[("t.xsd".to_string(), SCHEMA.to_string())]).unwrap();
    let xml = r#"<Root xmlns="urn:t"><Agreement>a</Agreement><Settlement><Currency>EUR</Currency></Settlement></Root>"#;
    let doc = roxmltree::Document::parse(xml).unwrap();
    let errors: Vec<String> = set.validate(&doc).into_iter().map(|e| e.message).collect();
    assert_eq!(errors.len(), 2, "{errors:#?}");
    assert!(errors[0].starts_with("cvc-complex-type.2.4.a: Invalid content was found starting with element '{\"urn:t\":Agreement}'"), "{}", errors[0]);
    assert!(errors[1].starts_with("cvc-complex-type.2.4.b: The content of element 'Settlement' is not complete."), "{}", errors[1]);
}
