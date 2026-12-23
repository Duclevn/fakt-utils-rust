//! The Overview card. All rows are ready for display in the requested language.
use crate::{Language, code_lists::country_name, peppol_view::directory_search_name};
use fakt_core::{
    analyze::{PartyDetails, XmlInvoiceAnalysis},
    document::InvoiceSummary,
    peppol::{EndpointCandidate, EndpointState, Party},
};

const TYPE_NAMES: &[(&str, &str)] = &[
    ("71", "request.for.payment"),
    ("80", "debit.note.related.to.goods.or.services"),
    ("82", "metered.services.invoice"),
    ("84", "debit.note.related.to.financial.adjustments"),
    ("102", "tax.notification"),
    ("218", "final.payment.request.based.on.completion.of"),
    ("219", "payment.request.for.completed.units"),
    ("326", "partial.invoice"),
    ("331", "commercial.invoice.which.includes.a.packing.list"),
    ("380", "commercial.invoice"),
    ("382", "commission.note"),
    ("383", "debit.note"),
    ("384", "corrected.invoice"),
    ("386", "prepayment.invoice"),
    ("388", "tax.invoice"),
    ("389", "self.billed.invoice"),
    ("393", "factored.invoice"),
    ("395", "consignment.invoice"),
    ("553", "forwarder.s.invoice.discrepancy.report"),
    ("575", "insurer.s.invoice"),
    ("623", "forwarder.s.invoice"),
    ("751", "invoice.information.for.accounting.purposes"),
    ("780", "freight.invoice"),
    ("817", "claim.notification"),
    ("870", "consular.invoice"),
    ("875", "partial.construction.invoice"),
    ("876", "partial.final.construction.invoice"),
    ("877", "final.construction.invoice"),
    ("81", "credit.note.related.to.goods.or.services"),
    ("83", "credit.note.related.to.financial.adjustments"),
    ("381", "credit.note"),
    ("396", "factored.credit.note"),
    ("532", "forwarder.s.credit.note"),
    ("261", "self.billed.credit.note"),
    ("527", "self.billed.debit.note"),
];

pub fn type_display(lang: Language, code: &str) -> String {
    let code = code.trim();
    match TYPE_NAMES.iter().find(|(c, _)| *c == code) {
        Some((_, key)) => format!("{code} ({})", lang.text(key)),
        None => code.into(),
    }
}

fn dash(v: &str) -> String {
    if v.trim().is_empty() {
        "—".into()
    } else {
        v.to_string()
    }
}

/// `InvoiceOverview.isoDate`: 20180305 reads 2018-03-05.
pub fn iso_date(v: &str) -> String {
    let d = v.trim();
    if d.len() == 8 && d.chars().all(|c| c.is_ascii_digit()) {
        format!("{}-{}-{}", &d[..4], &d[4..6], &d[6..])
    } else {
        v.to_string()
    }
}

/// `DesktopUi.amountLabel`.
fn amount(v: &str, currency: &str) -> String {
    let value = dash(v);
    if currency.trim().is_empty() || value == "—" {
        value
    } else {
        format!("{value} {currency}")
    }
}

/// `DesktopUi.syntaxLabel`.
pub fn syntax_label(id: &str) -> String {
    match dash(id).to_lowercase().as_str() {
        "cii" => "UN/CEFACT CII".into(),
        "ubl" => "OASIS UBL".into(),
        "cdar" => "UN/CEFACT CDAR".into(),
        "—" => "—".into(),
        _ => id.to_string(),
    }
}

pub fn format_display(lang: Language, name: &str) -> String {
    match name {
        "Standalone XML" => lang.text("format.standalone.xml").into(),
        "Hybrid PDF invoice" => lang.text("format.hybrid.pdf.invoice").into(),
        _ => match name.strip_suffix(" hybrid PDF") {
            Some(kind) => lang.format("format.hybrid.pdf", &[kind]),
            None => dash(name),
        },
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub label: &'static str,
    pub value: String,
    pub strong: bool,
    pub hint: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LookupTarget {
    Available(String),
    Unavailable {
        state: Option<EndpointState>,
        reason: String,
    },
}

pub fn lookup_target(lang: Language, endpoint: Option<&EndpointCandidate>) -> LookupTarget {
    let state = endpoint.map(|e| e.state);
    let scheme = endpoint.map_or("", |e| e.scheme.as_str());
    if let Some(id) = endpoint
        .filter(|e| e.eligible())
        .and_then(|e| e.participant_id.as_ref())
    {
        return LookupTarget::Available(id.display_value());
    }
    use EndpointState::*;
    let key = match state {
        None => "no.endpoint.id.electronic.address.is.declared",
        Some(Missing) if scheme.trim().is_empty() => "endpoint.MISSING",
        Some(Missing) => "endpoint.empty",
        Some(Email) => "endpoint.EMAIL",
        Some(MissingScheme) => "endpoint.MISSING_SCHEME",
        Some(InvalidScheme) => "endpoint.INVALID_SCHEME",
        Some(NonRegistrable) => "endpoint.NON_REGISTRABLE",
        Some(InvalidValue | Eligible) => "endpoint.INVALID_VALUE",
    };
    LookupTarget::Unavailable {
        state,
        reason: lang.format(key, &[scheme]),
    }
}

#[derive(Debug, Clone)]
pub struct PartyView {
    pub party: Party,
    pub rows: Vec<Row>,
    pub lookup: LookupTarget,
    pub search_name: String,
    pub warning: bool,
}

impl PartyView {
    /// A Directory action only fills the search field. The user starts the search.
    pub fn tooltip(&self, lang: Language) -> String {
        match &self.lookup {
            LookupTarget::Available(id) => lang.format("lookup.networks", &[id]),
            LookupTarget::Unavailable { .. } if !self.search_name.is_empty() => {
                lang.text("put.this.name.in.the.peppol.search").into()
            }
            LookupTarget::Unavailable { reason, .. } => reason.clone(),
        }
    }
}

pub fn country_display(lang: Language, code: &str) -> String {
    match country_name(lang, code) {
        Some(name) => format!("{name} ({})", code.trim().to_uppercase()),
        None => code.trim().into(),
    }
}

fn scheme_display(lang: Language, c: &EndpointCandidate) -> String {
    if c.scheme.trim().is_empty() {
        return lang.text("not.available").into();
    }
    if c.scheme_name.trim().is_empty() {
        c.scheme.clone()
    } else {
        format!("{} — {}", c.scheme, c.scheme_name)
    }
}

pub fn party_view(lang: Language, analysis: &XmlInvoiceAnalysis, party: Party) -> PartyView {
    let seller = party == Party::Seller;
    let summary = &analysis.summary;
    let name = if seller {
        &summary.seller_name
    } else {
        &summary.buyer_name
    };
    let details: PartyDetails = analysis.party(party);
    let endpoint = analysis.peppol_endpoints.iter().find(|e| e.party == party);
    let lookup = lookup_target(lang, endpoint);
    let unavailable = lang.text("not.available");
    let mut rows = Vec::new();
    let mut add = |key: &str, value: String, hint: String| {
        rows.push(Row {
            label: lang.text(key),
            value,
            hint,
            strong: false,
        })
    };
    add(
        "company.name",
        if name.trim().is_empty() {
            unavailable.into()
        } else {
            name.trim().into()
        },
        String::new(),
    );
    if !details.vat_id.is_empty() {
        add(
            "vat.id",
            details.vat_id,
            lang.text(if seller {
                "seller.vat.identifier.bt.31"
            } else {
                "buyer.vat.identifier.bt.48"
            })
            .into(),
        );
    } else if !details.tax_registration_id.is_empty() {
        add(
            "tax.number",
            details.tax_registration_id,
            lang.text(if seller {
                "seller.tax.registration.identifier.bt.32"
            } else {
                "buyer.tax.registration.identifier"
            })
            .into(),
        );
    }
    if !details.country_code.is_empty() {
        add(
            "country",
            country_display(lang, &details.country_code),
            lang.text(if seller {
                "seller.country.code.bt.40"
            } else {
                "buyer.country.code.bt.55"
            })
            .into(),
        );
    }
    let address = lang.text(if seller {
        "seller.electronic.address.bt.34"
    } else {
        "buyer.electronic.address.bt.49"
    });
    match (endpoint, &lookup) {
        (Some(c), LookupTarget::Available(id)) => add(
            "participant.id",
            id.clone(),
            format!("{}\n{address}", scheme_display(lang, c)),
        ),
        (Some(c), _) if !c.address.trim().is_empty() => add(
            "endpoint.id",
            c.address.trim().into(),
            if c.scheme.trim().is_empty() {
                address.into()
            } else {
                format!("schemeID {}\n{address}", scheme_display(lang, c))
            },
        ),
        _ => add("participant.id", unavailable.into(), address.into()),
    }
    let search_name = directory_search_name(matches!(lookup, LookupTarget::Available(_)), name);
    let warning = endpoint.is_some_and(|c| {
        matches!(
            c.state,
            EndpointState::MissingScheme
                | EndpointState::InvalidScheme
                | EndpointState::InvalidValue
        )
    });
    PartyView {
        party,
        rows,
        lookup,
        search_name,
        warning,
    }
}

#[derive(Debug, Clone)]
pub struct Overview {
    pub invoice: Vec<Row>,
    pub amounts: Vec<Row>,
    pub seller: PartyView,
    pub buyer: PartyView,
    pub format: Vec<Row>,
    pub profile: String,
}

pub fn overview(lang: Language, analysis: &XmlInvoiceAnalysis, format_name: &str) -> Overview {
    let s: &InvoiceSummary = &analysis.summary;
    let row = |key: &str, value: String| Row {
        label: lang.text(key),
        value,
        strong: false,
        hint: String::new(),
    };
    let mut invoice = vec![row("invoice.number", dash(&s.invoice_id))];
    if !s.type_code.trim().is_empty() {
        invoice.push(row("type.code", type_display(lang, &s.type_code)));
    }
    invoice.extend([
        row("issue.date", dash(&iso_date(&s.issue_date))),
        row("line.items", s.line_count.to_string()),
        row("currency", dash(&s.currency)),
    ]);
    let amounts = vec![
        Row {
            strong: true,
            ..row("amount.due", amount(&s.due_payable, &s.currency))
        },
        row("grand.total", amount(&s.grand_total, &s.currency)),
        row("tax.total", amount(&s.tax_total, &s.currency)),
    ];
    let format = vec![
        row("format", format_display(lang, format_name)),
        row("xml.syntax", syntax_label(&s.syntax_id)),
        row("profile", dash(&s.profile_name)),
        row("guideline", dash(&s.guideline_id)),
        Row {
            label: "VESID",
            value: dash(&s.ves_id),
            strong: false,
            hint: String::new(),
        },
    ];
    Overview {
        invoice,
        amounts,
        seller: party_view(lang, analysis, Party::Seller),
        buyer: party_view(lang, analysis, Party::Buyer),
        format,
        profile: s.profile_name.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_type_codes_dates_and_syntaxes_as_the_java_card() {
        assert_eq!(
            "380 (Commercial invoice)",
            type_display(Language::En, " 380 ")
        );
        assert_eq!("999", type_display(Language::En, "999"));
        assert_eq!("", type_display(Language::En, ""));
        assert_eq!("2018-03-05", iso_date("20180305"));
        assert_eq!("2018-03-05", iso_date("2018-03-05"));
        assert_eq!("UN/CEFACT CII", syntax_label("cii"));
        assert_eq!("OASIS UBL", syntax_label("ubl"));
        assert_eq!("529.87 EUR", amount("529.87", "EUR"));
        assert_eq!("—", amount("", "EUR"));
    }

    #[test]
    fn endpoint_warning_and_scheme_hint_follow_java() {
        let mut a = fakt_core::analyze::analyze_xml(include_bytes!(
            "../../fakt-core/tests/data/anonymize-cii.xml"
        ))
        .unwrap();
        a.summary.seller_name = "Acme".into();
        a.peppol_endpoints = vec![EndpointCandidate {
            party: Party::Seller,
            address: "123".into(),
            scheme: "9999".into(),
            scheme_name: "Example".into(),
            state: EndpointState::InvalidScheme,
            participant_id: None,
            message: String::new(),
        }];
        let seller = party_view(Language::En, &a, Party::Seller);
        assert!(seller.warning);
        assert_eq!(seller.search_name, "Acme");
        assert_eq!(
            seller.rows.last().unwrap().hint,
            "schemeID 9999 — Example\nSeller electronic address (BT-34)"
        );
        assert!(
            matches!(seller.lookup,LookupTarget::Unavailable{reason,..} if reason.contains("9999"))
        );
    }

    #[test]
    fn translates_labels_and_type_names_but_keeps_data() {
        let mut a = fakt_core::analyze::analyze_xml(include_bytes!(
            "../../fakt-core/tests/data/anonymize-cii.xml"
        ))
        .unwrap();
        a.summary.type_code = "380".into();
        a.summary.seller_name = "Invoice".into();
        let v = overview(Language::Fr, &a, "Standalone XML");
        assert_eq!(v.invoice[1].value, "380 (Facture commerciale)");
        assert_eq!(v.seller.rows[0].value, "Invoice");
        assert_eq!(v.format[0].value, "XML autonome");
        assert_eq!(
            format_display(Language::En, "XYZ hybrid PDF"),
            "XYZ hybrid PDF"
        );
    }
}
