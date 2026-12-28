//! What the Overview says about the document on screen, and what can be made from it. Both are worked out
//! once for each state of the invoice.

use crate::app::{App, State};
use crate::rows::fill;
use crate::{AppWindow, Overview, OverviewRow, PartyCard};
use fakt_app::Document;
use fakt_app::checks::Facts;
use fakt_core::peppol::{ParticipantId, Party, parse_participant_id};
use fakt_views::Language;
use fakt_views::actions::{self, ConversionReasons};
use fakt_views::overview::{self, LookupTarget, PartyView, Row};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::sync::Arc;

/// What is on screen of an invoice, and what it was made from.
#[derive(Default)]
pub struct Shown {
    of: Option<(Arc<Facts>, bool, Option<Party>)>,
    pub view: Option<overview::Overview>,
    /// Why something cannot be made from the document.
    pub reasons: Option<ConversionReasons>,
}

/// The longest word of letters. Identifiers and the like may be broken anywhere.
fn longest_word(value: &str) -> &str {
    let is_word = |w: &&str| w.chars().all(|c| c.is_alphabetic() || matches!(c, '\'' | '\u{2019}'));
    value.split(|c: char| c.is_whitespace() || "()[].,;-".contains(c)).filter(is_word).max_by_key(|w| w.chars().count()).unwrap_or_default()
}

fn row(lang: Language, r: &Row) -> OverviewRow {
    // English labels and words are short.
    let word = if lang == Language::En { "" } else { longest_word(&r.value) };
    OverviewRow { label: r.label.into(), value: (&*r.value).into(), strong: r.strong, hint: (&*r.hint).into(), word: word.into() }
}
fn rows(lang: Language, rows: &[Row]) -> Vec<OverviewRow> {
    rows.iter().map(|r| row(lang, r)).collect()
}

fn card(lang: Language, party: &PartyView, is_active: bool) -> PartyCard {
    let can_look_up = matches!(party.lookup, LookupTarget::Available(_));
    let can_search = !party.search_name.is_empty();
    PartyCard {
        rows: ModelRc::new(VecModel::from(rows(lang, &party.rows))),
        button: lang.text(if can_look_up || !can_search { "peppol.lookup" } else { "search.directory" }).into(),
        tip: party.tooltip(lang).into(),
        enabled: can_look_up || can_search,
        reason: match &party.lookup {
            LookupTarget::Unavailable { reason, .. } => reason.into(),
            LookupTarget::Available(_) => SharedString::default(),
        },
        warning: party.warning,
        active: is_active,
    }
}

impl Shown {
    pub fn party(&self, party: Party) -> Option<&PartyView> {
        self.view.as_ref().map(|v| if party == Party::Seller { &v.seller } else { &v.buyer })
    }
    /// The party of the document whose ID this is.
    pub fn party_of(&self, id: &str) -> Option<Party> {
        let is_its = |p: &Party| matches!(self.party(*p).map(|v| &v.lookup), Some(LookupTarget::Available(its)) if its.eq_ignore_ascii_case(id.trim()));
        [Party::Seller, Party::Buyer].into_iter().find(is_its)
    }

    /// Whether this is the ID the party is looked up by.
    pub fn is_id_of(&self, party: Party, id: Option<&ParticipantId>) -> bool {
        let its = self.party(party).and_then(|v| if let LookupTarget::Available(its) = &v.lookup { parse_participant_id(its).ok() } else { None });
        its.is_some() && its.as_ref() == id
    }

    /// Shows a document. True when something changed.
    pub fn show(&mut self, ui: &AppWindow, lang: Language, d: &Document, active: Option<Party>) -> bool {
        let global = ui.global::<Overview>();
        global.set_outdated(d.facts().is_broken);
        let is_same =
            |(facts, has_pdf, party): &(Arc<Facts>, bool, Option<Party>)| Arc::ptr_eq(facts, d.facts()) && *has_pdf == d.pdf().is_some() && *party == active;
        if self.of.as_ref().is_some_and(is_same) {
            return false;
        }
        self.of = Some((d.facts().clone(), d.pdf().is_some(), active));
        let facts = d.facts();
        // An invoice that was never readable has nothing to say; its rows are there all the same.
        let nothing = || fakt_core::analyze::analyze_xml(b"<nothing/>").ok();
        let Some(analysis) = facts.analysis.clone().or_else(nothing) else { return true };
        let v = overview::overview(lang, &analysis, facts.format);
        self.reasons = Some(actions::reasons_for(lang, &analysis, d.made().is_some(), d.pdf().is_some()));
        let mut labels: Vec<&str> = [&v.invoice, &v.amounts, &v.seller.rows, &v.buyer.rows, &v.format].into_iter().flatten().map(|r| r.label).collect();
        labels.sort_unstable();
        labels.dedup();
        let words = labels.iter().flat_map(|l| l.split(' ')).flat_map(|w| w.split_inclusive('-'));
        global.set_translated(lang != Language::En);
        fill(global.get_words(), words.map(SharedString::from).collect(), |m| global.set_words(m));
        fill(global.get_labels(), labels.into_iter().map(SharedString::from).collect(), |m| global.set_labels(m));
        fill(global.get_invoice(), rows(lang, &v.invoice), |m| global.set_invoice(m));
        fill(global.get_amounts(), rows(lang, &v.amounts), |m| global.set_amounts(m));
        fill(global.get_format(), rows(lang, &v.format), |m| global.set_format(m));
        global.set_seller(card(lang, &v.seller, active == Some(Party::Seller)));
        global.set_buyer(card(lang, &v.buyer, active == Some(Party::Buyer)));
        self.view = Some(v);
        true
    }

    pub fn forget(&mut self) {
        *self = Shown::default();
    }
}

impl App {
    /// Why something cannot be made from the document now, or nothing.
    pub fn why_not(&self, which: impl Fn(&ConversionReasons) -> &Option<String>) -> String {
        self.why_not_in(&self.state.borrow(), which)
    }
    pub fn why_not_in(&self, state: &State, which: impl Fn(&ConversionReasons) -> &Option<String>) -> String {
        let lang = self.language();
        match (state.session.document(), &state.overview.reasons) {
            (Some(d), Some(reasons)) => match which(reasons) {
                Some(why) => why.clone(),
                None if d.facts().is_broken => lang.text("xml.is.not.currently.well.formed").into(),
                None => String::new(),
            },
            _ => lang.text("open.an.invoice.first").into(),
        }
    }
}
