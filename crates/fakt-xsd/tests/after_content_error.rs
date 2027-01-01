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

/// The order and the number of the errors are those of the JDK (`XMLSchemaValidator`): attributes by name, children
/// before their parent, and a value with an element in it is judged by the text of the last element in it.
#[test]
fn reports_in_the_order_of_the_jdk() {
    let schema = r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Root">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="Rate" maxOccurs="2"><xs:complexType><xs:simpleContent><xs:extension base="xs:decimal"/></xs:simpleContent></xs:complexType></xs:element>
      </xs:sequence>
    </xs:complexType>
  </xs:element>
  <xs:element name="Amount" type="xs:decimal"/>
</xs:schema>"#;
    let set = fakt_xsd::SchemaSet::from_sources(&[("t.xsd".to_string(), schema.to_string())]).unwrap();
    let xml = r#"<Root b="1" a="1">x<Rate>10<Amount>7</Amount></Rate><Rate>10<Amount>y</Amount></Rate></Root>"#;
    let doc = roxmltree::Document::parse(xml).unwrap();
    let errors: Vec<String> = set.validate(&doc).into_iter().map(|e| e.message).collect();
    let expected = [
        "cvc-complex-type.3.2.2: Attribute 'a'",
        "cvc-complex-type.3.2.2: Attribute 'b'",
        "cvc-complex-type.2.2: Element 'Rate'",
        "cvc-datatype-valid.1.2.1: 'y'",
        "cvc-type.3.1.3: The value 'y' of element 'Amount'",
        "cvc-complex-type.2.2: Element 'Rate'",
        "cvc-datatype-valid.1.2.1: 'y'",
        "cvc-complex-type.2.2: Element 'Rate'",
        "cvc-complex-type.2.3: Element 'Root'",
    ];
    assert_eq!(errors.len(), expected.len(), "{errors:#?}");
    for (error, start) in errors.iter().zip(expected) {
        assert!(error.starts_with(start), "{start} in {errors:#?}");
    }
}
