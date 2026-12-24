use fakt_xsd::SchemaSet;

fn schema(body: &str) -> Result<SchemaSet, fakt_xsd::SchemaError> {
    SchemaSet::from_sources(&[(
        "test.xsd".into(),
        format!(r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">{body}</xs:schema>"#),
    )])
}

fn valid(schema: &SchemaSet, content: &str) -> bool {
    let xml = format!(
        r#"<v xmlns:i="http://www.w3.org/2001/XMLSchema-instance" xmlns:xs="http://www.w3.org/2001/XMLSchema" {content}</v>"#
    );
    schema
        .validate(&roxmltree::Document::parse(&xml).unwrap())
        .is_empty()
}

#[test]
fn nil_does_not_disable_attribute_checks() {
    let schema = schema(
        r#"<xs:element name="v" nillable="1"><xs:complexType>
        <xs:attribute name="key" use="required"/></xs:complexType></xs:element>"#,
    )
    .unwrap();
    for value in [" 1 ", "true", "0", "false"] {
        assert!(valid(&schema, &format!("key='k' i:nil='{value}'>")));
    }
    for content in [
        "i:nil='1'>",
        "key='k' i:nil='1'> ",
        "key='k' i:nil='maybe'>",
        "key='k' i:bogus='x'>",
    ] {
        assert!(!valid(&schema, content), "{content}");
    }
}

#[test]
fn derived_type_must_be_allowed_and_must_validate() {
    let declarations = r#"<xs:simpleType name="small"><xs:restriction base="xs:integer">
        <xs:maxInclusive value="10"/></xs:restriction></xs:simpleType>"#;
    let s = schema(&format!(
        "{declarations}<xs:element name='v' type='xs:decimal'/>"
    ))
    .unwrap();
    assert!(valid(&s, "i:type=' small '>10"));
    assert!(!valid(&s, "i:type='small'>11"));
    assert!(!valid(&s, "i:type='xs:string'>10"));
    assert!(!valid(&s, "i:type='unknown:small'>10"));
    assert!(!valid(&s, "i:bogus='x'>10"));
    let s = schema(&format!(
        "{declarations}<xs:element name='v' type='xs:decimal' block='restriction'/>"
    ))
    .unwrap();
    assert!(!valid(&s, "i:type='small'>10"));
}

#[test]
fn decimal_and_whitespace_facets() {
    let s = schema(
        r#"<xs:element name="v"><xs:simpleType><xs:restriction base="xs:decimal">
        <xs:maxInclusive value="100.02"/></xs:restriction></xs:simpleType></xs:element>"#,
    )
    .unwrap();
    assert!(valid(&s, ">100.0200"));
    assert!(!valid(&s, ">100.0200000000000000000000000000000001"));
    let s = schema(
        r#"<xs:element name="v"><xs:simpleType><xs:restriction base="xs:string">
        <xs:pattern value="\S+\s\S+"/></xs:restriction></xs:simpleType></xs:element>"#,
    )
    .unwrap();
    assert!(valid(&s, ">a b"));
    assert!(!valid(&s, ">a&#160;b"));
}

#[test]
fn groups_are_resolved_after_loading() {
    let element =
        "<xs:element name='v'><xs:complexType><xs:group ref='a'/></xs:complexType></xs:element>";
    let group = "<xs:group name='a'><xs:sequence><xs:group ref='b'/></xs:sequence></xs:group>";
    assert!(schema(&format!("{element}{group}")).is_err());
    assert!(schema(&format!("{element}{group}<xs:group name='b'><xs:sequence><xs:group ref='a'/></xs:sequence></xs:group>")).is_err());
    let s = schema(&format!("{element}{group}<xs:group name='b'><xs:sequence><xs:element name='x'/></xs:sequence></xs:group>")).unwrap();
    assert!(valid(&s, "><x/>"));
    assert!(!valid(&s, ">"));
}
