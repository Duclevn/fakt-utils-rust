//! The core explains a Peppol lookup and its own validation notices in English sentences, which this says in the
//! language of the app (`CoreSentences`). A text is one or more of the sentences below, in order; anything else, such as
//! the message of a validator's rule, stays as it is.
use crate::Language;
use std::borrow::Cow;

/// The English texts of these keys are what the core writes.
const SENTENCES: [&str; 97] = [
    "compatibility.lookup.in.progress",
    "compatibility.unavailable",
    "compatibility.not.published",
    "compatibility.inconclusive",
    "compatibility.business.process",
    "compatibility.no.definition",
    "compatibility.deprecated",
    "compatibility.wildcard",
    "compatibility.removed",
    "compatibility.abstract",
    "compatibility.registration.removed",
    "compatibility.cannot.verify",
    "compatibility.not.allowed",
    "compatibility.metadata.unavailable",
    "compatibility.unresolved",
    "compatibility.no.allowed.set",
    "compatibility.active.processes",
    "compatibility.no.endpoint.for.process",
    "compatibility.no.active.endpoint",
    "compatibility.supported",
    "lookup.result.not.registered",
    "lookup.result.active",
    "lookup.result.unverified",
    "lookup.result.no.endpoint",
    "rules.not.run.business",
    "rules.not.run.ctc",
    "notice.no.rule.set",
    "notice.no.base.rule.set",
    "notice.no.base.vesid",
    "notice.no.vesid",
    "notice.no.ctc",
    "notice.no.version",
    "notice.pdf.not.validated",
    "notice.xml.not.validated",
    "notice.at.version",
    "notice.at.scope",
    "notice.at.document.type",
    "notice.at.supplier",
    "notice.at.email",
    "notice.at.delivery",
    "notice.at.delivery.text",
    "notice.at.order",
    "notice.at.order.position",
    "notice.at.one.order",
    "notice.at.lines",
    "notice.at.base.quantity",
    "notice.at.discount",
    "notice.at.discounts",
    "notice.at.payment",
    "notice.at.no.payment",
    "notice.at.payment.method",
    "notice.at.account",
    "notice.at.iban",
    "notice.at.direct.debit",
    "notice.it.version",
    "notice.it.scope",
    "notice.it.lot",
    "notice.it.format",
    "notice.it.recipient",
    "notice.it.recipient.abroad",
    "notice.it.mailbox",
    "notice.it.vat.number",
    "notice.it.date",
    "notice.it.number",
    "notice.it.credit.note",
    "notice.it.fund.withholding",
    "notice.it.line.withholding",
    "notice.it.buyer",
    "notice.it.buyer.vat",
    "notice.it.parties.differ",
    "notice.it.parties.same",
    "notice.it.seller.abroad",
    "notice.it.seller.italian",
    "notice.it.one.italian",
    "notice.it.no.zero.rate",
    "notice.it.line.total",
    "notice.it.split.payment",
    "notice.it.tax",
    "notice.it.missing.rate",
    "notice.it.missing.nature",
    "notice.it.taxable",
    "notice.it.rate",
    "notice.it.nature",
    "notice.it.nature.unexpected",
    "notice.it.nature.retired",
    "notice.it.adjustment",
    "notice.it.duplicate",
    "notice.pl.version",
    "notice.pl.scope",
    "notice.pl.encoding",
    "notice.pl.size",
    "notice.pl.old.structure",
    "notice.pl.instruction",
    "notice.pl.character",
    "notice.pl.date",
    "notice.pl.nip",
    "notice.pl.nip.unit",
];

pub fn text(lang: Language, said: &str) -> Cow<'_, str> {
    if lang == Language::En {
        return said.into();
    }
    let mut rest = said;
    let mut translated = Vec::new();
    while !rest.is_empty() {
        let found = SENTENCES.iter().find_map(|key| {
            let mut values = Vec::new();
            // The slots of the English sentences are in order: {0}, {1}, {2}.
            let mut parts = Language::En.text(key).split('{').enumerate().map(|(i, part)| if i == 0 { part } else { &part[2..] });
            let tail = values_between(parts.next().map(|first| rest.strip_prefix(first))??, &parts.collect::<Vec<_>>(), &mut values)?;
            Some((lang.format(key, &values), tail))
        });
        let Some((sentence, tail)) = found else {
            return said.into();
        };
        translated.push(sentence);
        rest = tail.trim_start_matches(' ');
    }
    translated.join(" ").into()
}

/// What stands in `text` before each of `parts`, and what follows the last one.
fn values_between<'a>(text: &'a str, parts: &[&str], values: &mut Vec<&'a str>) -> Option<&'a str> {
    let Some((part, others)) = parts.split_first() else { return Some(text) };
    if part.is_empty() {
        values.push(text);
        return (!text.is_empty()).then_some("");
    }
    text.match_indices(part).filter(|(at, _)| *at > 0).find_map(|(at, _)| {
        let after = &text[at + part.len()..];
        // A value holds no sentence end of its own: process identifiers have dots but no dot and space.
        if *part == "." && !(after.is_empty() || after.starts_with(' ')) {
            return None;
        }
        let kept = values.len();
        values.push(&text[..at]);
        let tail = values_between(after, others, values);
        if tail.is_none() {
            values.truncate(kept);
        }
        tail
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROCESS: &str = "urn:fdc:peppol.eu:2017:poacc:billing:01:1.0";

    #[test]
    fn reasons_are_said_sentence_by_sentence() {
        for lang in Language::ALL {
            assert_eq!(text(lang, "Invoice document type or SMP lookup result is unavailable."), lang.text("compatibility.unavailable"));
            let raw = format!(
                "The invoice's business process (BT-23) S1 is not a Peppol transport process. The transport process is unresolved; select an \
                 allowed process. Active allowed AS4 v2 processes: {PROCESS}, {PROCESS}."
            );
            let expected = [
                lang.format("compatibility.business.process", &["S1"]),
                lang.text("compatibility.unresolved").into(),
                lang.format("compatibility.active.processes", &[&format!("{PROCESS}, {PROCESS}")]),
            ];
            assert_eq!(text(lang, &raw), expected.join(" "));
            let unknown = format!("{raw} Something new.");
            assert_eq!(text(lang, &unknown), unknown);
        }
    }

    #[test]
    fn notices_keep_their_values() {
        for lang in Language::ALL {
            let said = |key, values: &[&str]| lang.format(key, values);
            assert_eq!(
                text(lang, "No phive rule set is registered for VESID eu.cen.en16931:ubl:1.3.15."),
                said("notice.no.rule.set", &["eu.cen.en16931:ubl:1.3.15"])
            );
            assert_eq!(
                text(lang, "Version 9.9 of rule set fr.ctc:ubl-invoice is not registered. Registered versions, newest first: 1.4-04, 1.3.1."),
                said("notice.no.version", &["9.9", "fr.ctc:ubl-invoice", "1.4-04, 1.3.1"])
            );
            assert_eq!(text(lang, "Could not validate PDF with Kaltblut: Line 1.\nLine 2"), said("notice.pdf.not.validated", &["Line 1.\nLine 2"]));
            assert_eq!(text(lang, "Registered, but some Billing metadata could not be verified."), said("lookup.result.unverified", &[]));
        }
    }

    /// The English texts repeat the core's, so a sentence that changes there shows here.
    #[test]
    fn the_english_texts_are_those_of_the_core() {
        let core = [
            include_str!("../../fakt-core/src/national/ebinterface.rs"),
            include_str!("../../fakt-core/src/national/fatturapa.rs"),
            include_str!("../../fakt-core/src/national/ksef.rs"),
            include_str!("../../fakt-core/src/pdf.rs"),
            include_str!("../../fakt-core/src/peppol.rs"),
            include_str!("../../fakt-core/src/peppol_network.rs"),
            include_str!("../../fakt-core/src/validate.rs"),
        ]
        .concat();
        for key in SENTENCES {
            let start = Language::En.text(key).split('{').next().unwrap().trim_end_matches([' ', ':', '.']);
            // The core puts these together.
            let start = start.replace("The business rules", "{lead}").replace("The France CTC rules", "{lead}");
            assert!(core.contains(&start), "{key}: {start}");
        }
    }
}
