//! What the JDK's schema validator takes, as tools/rule-parity/Schemas.java recorded it.

use std::path::Path;

use fakt_xsd::SchemaSet;

fn table(name: &str) -> Vec<Vec<String>> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/rule-parity").join(name);
    let text = std::fs::read_to_string(path).unwrap();
    text.lines().map(|line| line.split('\t').map(unescape).collect()).collect()
}

fn unescape(text: &str) -> String {
    let (mut out, mut rest) = (Vec::new(), text.as_bytes());
    while let [first, after @ ..] = rest {
        if *first == b'\\' {
            out.push(u8::from_str_radix(std::str::from_utf8(&after[..2]).unwrap(), 16).unwrap());
            rest = &after[2..];
        } else {
            out.push(*first);
            rest = after;
        }
    }
    String::from_utf8(out).unwrap()
}

fn valid(set: &SchemaSet, xml: &str) -> bool {
    set.validate(&roxmltree::Document::parse(xml).unwrap()).is_empty()
}

#[test]
fn values_of_built_in_types() {
    const TYPES: &str = "string,normalizedString,token,language,Name,NCName,ID,IDREF,IDREFS,ENTITY,NMTOKEN,NMTOKENS,QName,anyURI,boolean,decimal,integer,nonNegativeInteger,positiveInteger,nonPositiveInteger,negativeInteger,long,int,short,byte,unsignedLong,unsignedInt,unsignedShort,unsignedByte,double,float,date,time,dateTime,duration,gYear,gYearMonth,gMonth,gMonthDay,gDay,base64Binary,hexBinary";
    let sets: Vec<(&str, SchemaSet)> = TYPES
        .split(',')
        .map(|t| {
            let schema = format!("<xs:schema xmlns:xs='http://www.w3.org/2001/XMLSchema'><xs:element name='e' type='xs:{t}'/></xs:schema>");
            (t, SchemaSet::from_sources(&[("e.xsd".into(), schema)]).unwrap())
        })
        .collect();
    let mut wrong = Vec::new();
    for row in table("datatypes.tsv") {
        let value: String = row[0].chars().map(|c| if c < ' ' || "&<>\"".contains(c) { format!("&#{};", c as u32) } else { c.to_string() }).collect();
        let xml = format!("<e xmlns:x='urn:x'>{value}</e>");
        for (name, set) in &sets {
            let java = row[1].split(',').any(|t| t == *name);
            if valid(set, &xml) != java {
                wrong.push(format!("{name} {:?}: Java {java}", row[0]));
            }
        }
    }
    wrong.sort();
    assert!(wrong.is_empty(), "{} differences\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn schemas_and_documents() {
    let mut wrong = Vec::new();
    for row in table("schemas.tsv") {
        let set = match SchemaSet::from_sources(&[("s.xsd".into(), row[1].clone())]) {
            Ok(set) => set,
            Err(e) => {
                wrong.push(format!("{}: {e}", row[0]));
                continue;
            }
        };
        if valid(&set, &row[2]) != (row[3] == "valid") {
            wrong.push(format!("{}: Java {}\t{}", row[0], row[3], row[2]));
        }
    }
    assert!(wrong.is_empty(), "{} differences\n{}", wrong.len(), wrong.join("\n"));
}
