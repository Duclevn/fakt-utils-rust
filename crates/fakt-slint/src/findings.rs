//! Validating, and what it found.

use crate::app::{App, rules_name};
use crate::rows::fill;
use crate::words;
use crate::{FindingFact, FindingRow, FindingView, clipboard};
use fakt_app::findings::Set;
use fakt_app::{Check, Document, DocumentId, Findings, Rules, Showing};
use fakt_core::report::{ValidationIssue, ValidationLayer, XSD_CODE};
use fakt_editor::Level;
use fakt_views::elements::{self, Target};
use fakt_views::findings::ValidationSet;
use fakt_views::ghosts::Source;
use fakt_views::versions::Versions;
use fakt_views::{Language, findings as report, validation};
use slint::{ComponentHandle, Model, ModelRc, ModelTracker, SharedString, VecModel};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A text is validated again this long after the last edit; longer when validating it takes long.
const PAUSE: Duration = Duration::from_millis(900);
/// What the window says of the invoice follows the text this soon.
const GLANCE: Duration = Duration::from_millis(400);
const LONGEST_PAUSE: Duration = Duration::from_secs(10);

/// When to validate, and what the user asked for.
#[derive(Default)]
pub struct Validating {
    /// The user asked for the validation under way, and wants to see what it finds.
    asked: bool,
    started: Option<Instant>,
    took: Duration,
    /// What the status line was told of the outcome.
    said: SharedString,
    pause: slint::Timer,
    glance: slint::Timer,
}

/// The findings as the list shows them, each set under its name when there are several. A large invoice has
/// thousands; only rows in sight are made.
struct FindingRows {
    findings: Arc<Findings>,
    listed: Vec<Set>,
    has_names: bool,
    language: Language,
}

impl FindingRows {
    fn of(d: &Document, language: Language) -> Option<FindingRows> {
        let findings = d.findings()?.clone();
        let listed = findings.sets.iter().filter(|s| d.filter().is_none_or(|set| s.group.set == set)).cloned().collect();
        Some(FindingRows { listed, has_names: findings.sets.len() > 1, findings, language })
    }
    /// What a row shows: a finding, or the name of a set.
    fn at(&self, mut row: usize) -> Option<Result<usize, &Set>> {
        for set in &self.listed {
            if self.has_names {
                if row == 0 {
                    return Some(Err(set));
                }
                row -= 1;
            }
            if row < set.items.len() {
                return Some(Ok(set.items.start + row));
            }
            row -= set.items.len();
        }
        None
    }
    fn row_of(&self, finding: usize) -> usize {
        let set = self.listed.iter().position(|s| s.items.contains(&finding)).unwrap_or(0);
        let before: usize = self.listed[..set].iter().map(|s| s.items.len()).sum();
        let within = self.listed.get(set).map_or(0, |s| finding.saturating_sub(s.items.start));
        before + within + if self.has_names { set + 1 } else { 0 }
    }
}

impl Model for FindingRows {
    type Data = FindingRow;
    fn row_count(&self) -> usize {
        self.listed.iter().map(|s| s.items.len() + usize::from(self.has_names)).sum()
    }
    fn row_data(&self, row: usize) -> Option<FindingRow> {
        let i = match self.at(row)? {
            Ok(i) => i,
            Err(set) => return Some(FindingRow { id: -1, message: set.group.header(self.language).into(), ..FindingRow::default() }),
        };
        let f = &self.findings.items[i];
        Some(FindingRow {
            id: i as i32,
            error: f.level == Level::Error,
            code: (&*self.findings.issue(i).code).into(),
            message: (&*f.message).into(),
            element: (&*f.element).into(),
            missing: f.missing.is_some(),
            line: f.line.map(|n| self.language.format("ln.format", &[&n.to_string()])).unwrap_or_default().into(),
        })
    }
    fn model_tracker(&self) -> &dyn ModelTracker {
        // A new validation makes a new model.
        &()
    }
}

impl App {
    /// Validates again once the user pauses, where that is due.
    pub fn validate_soon(self: &Rc<Self>) {
        let state = &*self.state.borrow();
        if !state.session.is_validation_due() {
            return state.validating.pause.stop();
        }
        let weak = Rc::downgrade(self);
        let pause = (state.validating.took / 2).clamp(PAUSE, LONGEST_PAUSE);
        state.validating.pause.start(slint::TimerMode::SingleShot, pause, move || {
            if let Some(app) = weak.upgrade() {
                app.validate(false);
            }
        });
    }

    /// Reads the invoice's profile and kind again once the user pauses.
    pub fn analyze_soon(self: &Rc<Self>) {
        let state = &*self.state.borrow();
        if !state.session.is_analysis_due() {
            return state.validating.glance.stop();
        }
        let weak = Rc::downgrade(self);
        state.validating.glance.start(slint::TimerMode::SingleShot, GLANCE, move || {
            if let Some(app) = weak.upgrade() {
                app.state.borrow_mut().session.analyze();
            }
        });
    }

    pub fn validate(&self, asked: bool) {
        if asked {
            self.uncover();
        }
        {
            let state = &mut *self.state.borrow_mut();
            let v = &mut state.validating;
            v.pause.stop();
            v.asked |= asked;
            v.started = Some(Instant::now());
            state.session.validate();
            // The findings about this very text may be there already.
            if !state.session.is_validating() && std::mem::take(&mut v.asked) {
                self.ui.set_drawer_open(is_worth_a_look(state.session.document()) || self.ui.get_drawer_open());
            }
        }
        self.refresh();
    }

    pub fn validated(&self, id: DocumentId) {
        let lang = self.language();
        // The findings of one in another tab are there when that is shown. What was asked about this one is
        // still to come.
        if self.with_document(|d| d.id()) != Some(id) {
            return self.refresh();
        }
        {
            let state = &mut *self.state.borrow_mut();
            let any = is_worth_a_look(state.session.document());
            let v = &mut state.validating;
            v.took = v.started.take().map_or(v.took, |s| s.elapsed());
            #[cfg(feature = "drive")]
            crate::drive::say(&format!("validated in {} ms", v.took.as_millis()));
            if std::mem::take(&mut v.asked) {
                if any {
                    self.ui.set_drawer_open(true);
                }
                if let Some(outcome) = state.session.document().and_then(|d| words::outcome(lang, d)) {
                    v.said = outcome.into();
                    self.ui.set_status(v.said.clone());
                }
            }
        }
        self.show_findings();
        self.refresh();
    }

    /// What was said of the outcome is about another text, or another document, than the one there is now.
    pub fn forget_outcome(&self) {
        let state = &mut *self.state.borrow_mut();
        let said = std::mem::take(&mut state.validating.said);
        if said.is_empty() {
            return;
        }
        if self.ui.get_status() == said {
            self.ui.set_status(SharedString::default());
        }
        // The lookup would bring it back when it closes.
        state.panel.forget(&said);
    }

    /// Shows the document's findings in the list, and by which rules they were found. The card goes on with
    /// the same finding as these have it, or goes away with it.
    pub fn show_findings(&self) {
        let (ui, lang) = (&self.ui, self.language());
        let state = &mut *self.state.borrow_mut();
        let document = state.session.document();
        if state.card {
            match document.and_then(|d| Some((d, finding_view(lang, d, d.selected()?)?))) {
                Some((_, view)) => ui.set_finding(view),
                None => state.card = false,
            }
        }
        let rows = document.and_then(|d| FindingRows::of(d, lang));
        let found = rows.as_ref().map(|r| r.findings.clone());
        let found = found.as_deref();
        ui.set_findings(rows.map(ModelRc::new).unwrap_or_default());
        ui.set_errors(found.map_or(0, |f| f.errors as i32));
        ui.set_warnings(found.map_or(0, |f| f.warnings as i32));
        ui.set_rules_not_run(found.is_some_and(|f| f.rules_not_run));

        let versions = found.and_then(|f| Versions::from_report(lang, &f.report));
        ui.set_rules_caption(versions.as_ref().map_or("", |v| v.caption).into());
        ui.set_rules(versions.as_ref().map(|v| v.result_label.as_str()).unwrap_or_default().into());
        ui.set_results_tip(document.map(|d| results_tip(lang, d, versions.as_ref())).unwrap_or_default().into());
        ui.set_version_name(versions.as_ref().map(|v| v.used_name.as_str()).unwrap_or_default().into());
        let several = versions.filter(Versions::show_picker);
        let (at, names) = several.map(|v| (v.selected, v.options.into_iter().map(|o| o.label.into()).collect())).unwrap_or_default();
        fill(ui.get_versions(), names, |m| ui.set_versions(m));
        ui.set_version(at as i32);

        let sets: Vec<ValidationSet> = found.map(filters).unwrap_or_default();
        let names = if sets.is_empty() {
            vec![]
        } else {
            [lang.text("all.sets")].into_iter().chain(sets.iter().map(|s| s.label(lang))).map(SharedString::from).collect()
        };
        fill(ui.get_sets(), names, |m| ui.set_sets(m));
        let chosen = document.and_then(Document::filter).and_then(|set| sets.iter().position(|s| *s == set));
        ui.set_set(chosen.map_or(0, |i| i as i32 + 1));
    }

    /// Lists the findings of one set, or of all.
    pub fn choose_set(&self, i: i32) {
        {
            let state = &mut *self.state.borrow_mut();
            let Some(d) = state.session.document_mut() else { return };
            let sets = d.findings().map(|f| filters(f)).unwrap_or_default();
            d.set_filter(usize::try_from(i - 1).ok().and_then(|i| sets.get(i).copied()));
            if d.selected().is_none() {
                state.card = false;
            }
        }
        self.show_findings();
        self.refresh();
    }

    /// Validates again by another version of the rules.
    pub fn choose_version(self: &Rc<Self>, i: i32) {
        let lang = self.language();
        let version = self.with_document(|d| {
            let versions = Versions::from_report(lang, &d.findings()?.report)?;
            versions.request(usize::try_from(i).ok()?).map(String::from)
        });
        if let Some(version) = version.flatten() {
            let state = &mut self.state.borrow_mut();
            let Some(profile) = state.session.document().map(|d| d.rules().profile) else { return };
            state.session.set_rules(Rules { profile, version });
        } else {
            return;
        }
        self.validate(true);
    }

    pub fn has_report(&self) -> bool {
        self.with_document(|d| d.findings().is_some()) == Some(true)
    }

    /// Chooses a finding by its number, or by where it is in the list.
    pub fn choose_finding(self: &Rc<Self>, i: i32) {
        const PAGE: usize = 6;
        let chosen = self.with_document(|d| {
            let listed = d.listed();
            let last = listed.end.checked_sub(1).filter(|last| *last >= listed.start)?;
            let now = d.selected().unwrap_or(listed.start);
            Some(match i {
                -1 => listed.start,
                -2 => last,
                -3 => (now + PAGE).min(last),
                -4 => now.saturating_sub(PAGE).max(listed.start),
                i => i as usize,
            })
        });
        self.show_finding(chosen.flatten());
    }

    /// Nothing is known about the document shown now.
    pub fn forget_validation(&self) {
        let v = &mut self.state.borrow_mut().validating;
        v.pause.stop();
        *v = Validating::default();
    }

    /// Goes to a finding: its card, over its place in the XML. The card of one without a place lies in the list.
    pub fn show_finding(self: &Rc<Self>, i: Option<usize>) {
        self.uncover();
        let before = self.text_top();
        let lang = self.language();
        let row = {
            let state = &mut *self.state.borrow_mut();
            let Some(d) = state.session.document_mut().filter(|d| !d.view.is_composing()) else { return };
            let had_filter = d.filter().is_some();
            let has_place = d.select(i);
            let Some((i, view)) = d.selected().and_then(|i| Some((i, finding_view(lang, d, i)?))) else { return };
            let (code, missing) = (view.code.clone(), view.missing.then(|| view.term.clone()));
            self.ui.set_finding(view);
            state.card = true;
            let mut said = None;
            if has_place {
                d.showing = Showing::Xml;
                self.ui.set_results_maximized(false);
                // The card is as high as its text needs at this width.
                let below = self.ui.get_finding_height() + 20.;
                match ghost_place(d, i) {
                    Some(place) => d.view.show_with_room(&state.painter.font, place, 24., below),
                    None => d.view.show_caret_with_room(&state.painter.font, 24., below),
                }
                let (line, column) = d.view.buffer.line_column(d.view.buffer.caret());
                let place = lang.format("xml.position", &[&line.to_string(), &column.to_string()]);
                said = Some(match missing.filter(|term| !term.is_empty()) {
                    Some(term) => lang.format("showing.where.format", &[&term, &place]),
                    None => lang.format(if d.check() == Check::Current { "issue.source" } else { "issue.source.stale" }, &[&code, &place]),
                });
            } else {
                self.ui.set_drawer_open(true);
            }
            // Going to one that was not listed brought all back.
            (had_filter && d.filter().is_none(), FindingRows::of(d, lang).map_or(0, |rows| rows.row_of(i)), said)
        };
        if row.0 {
            self.show_findings();
        }
        self.refresh();
        self.glide_from(before);
        self.ui.invoke_show_finding(row.1 as i32);
        if let Some(said) = row.2 {
            self.ui.set_status(said.into());
        }
        self.awake();
    }

    pub fn copy_finding(&self) {
        let lang = self.language();
        let text = self
            .with_document(|d| {
                let (f, i) = (d.findings()?, d.selected()?);
                let text = validation::format_issue(lang, f.issue(i));
                let text = if d.check() == Check::Current { text } else { report::out_of_date(lang, why_out_of_date(lang, d), &text) };
                Some((f.issue(i).code.clone(), text))
            })
            .flatten();
        if let Some((code, text)) = text {
            self.copied(&text, lang.format("copied.the.format", &[&code]));
        }
    }

    pub fn copy_report(&self) {
        let lang = self.language();
        let text = self
            .with_document(|d| {
                let is_current = d.check() == Check::Current;
                let reason = (!is_current).then(|| why_out_of_date(lang, d));
                Some((report::copy_report(lang, &d.findings()?.report, reason), is_current))
            })
            .flatten();
        if let Some((text, is_current)) = text {
            self.copied(
                &text,
                lang.text(if is_current { "copied.the.validation.report.to.the.clipboard" } else { "copied.the.previous.validation.report.out.of" }).into(),
            );
        }
    }

    /// Puts something on the clipboard and says so.
    pub fn copied(&self, text: &str, said: String) {
        if clipboard::copy(self.ui.window(), text) {
            self.ui.set_status(said.into());
        } else {
            self.ui.set_notice(self.language().text("app.not.copied").into());
        }
    }
}

/// By which rules, when, and what each set found, as Java says it on the button that hides the results.
fn results_tip(lang: Language, d: &Document, versions: Option<&Versions>) -> String {
    let Some((found, rules, at)) = d.last_run() else { return String::new() };
    let is_current = d.check() == Check::Current;
    let ran = report::run_summary(lang, rules_name(rules.profile), &found.report);
    let count = |key: &str, n| lang.count(key, n);
    let was = match (found.errors, found.warnings) {
        (0, 0) => lang.text("passed").to_string(),
        (0, n) => lang.format("validation.passed.with", &[&count("count.warnings", n)]),
        (n, _) => lang.format("validation.failed.count", &[&count("count.errors", n)]),
    };
    let stale = |text: String| if is_current { String::new() } else { text };
    let why = stale(why_out_of_date(lang, d).into());
    let parts = [
        stale(lang.format("was.format", &[&was])),
        rules_name(rules.profile).into(),
        versions.map(|v| v.result_label.clone()).unwrap_or_default(),
        at.into(),
        why.clone(),
        if is_current { ran } else { lang.format("stale.summary", &[&why, &ran]) },
    ];
    parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// Whether the results have something to read.
fn is_worth_a_look(d: Option<&Document>) -> bool {
    d.is_some_and(|d| d.failure().is_some() || d.findings().is_some_and(|f| !f.items.is_empty()))
}

fn why_out_of_date(lang: Language, d: &Document) -> &'static str {
    lang.text(if d.is_checked_text() { "validation.profile.changed" } else { "xml.changed" })
}

/// The sets there are to choose from. With one there is nothing to choose.
fn filters(f: &Findings) -> Vec<ValidationSet> {
    let mut sets: Vec<ValidationSet> = f.sets.iter().map(|s| s.group.set).collect();
    sets.sort();
    if sets.len() > 1 { sets } else { vec![] }
}

/// The row of the text that stands for the element a finding misses.
pub fn ghost_place(d: &Document, i: usize) -> Option<usize> {
    let f = d.findings()?.items.get(i)?;
    d.view.ghost_place(f.line?, f.missing.as_deref()?)
}

fn engine(lang: Language, layer: ValidationLayer) -> &'static str {
    use ValidationLayer::*;
    lang.text(match layer {
        Input => "input.checks",
        Ddd => "profile.detection.ddd",
        Phive => "invoice.rules.phive",
        Kaltblut => "factur.x.container.kaltblut",
        Mustang => return "Factur-X (Mustang)",
        Xml => "xml.structure",
        Save => "save.operation",
        other => return other.display_label(),
    })
}

fn role(lang: Language, role: &str) -> String {
    let text = validation::role_label(role).trim().to_string();
    match text.to_ascii_uppercase().as_str() {
        "ERROR" => lang.text("error").into(),
        "WARNING" | "WARN" => lang.text("warning").into(),
        "INFO" | "INFORMATION" => lang.text("finding.info").into(),
        _ => text,
    }
}

/// Where the list has the card of a finding without a place in the text; -1 when the text has it.
pub fn row_of_card(lang: Language, d: &Document) -> i32 {
    let i = d.selected().filter(|i| d.place_of(*i).is_none());
    i.and_then(|i| Some(FindingRows::of(d, lang)?.row_of(i) as i32)).unwrap_or(-1)
}

/// Why a finding has no place in the text.
fn why_no_place(lang: Language, issue: &ValidationIssue) -> String {
    let location = issue.location.trim();
    let reason = match () {
        _ if ValidationSet::from(issue.layer) == ValidationSet::PdfContainer => lang.text("this.finding.is.about.the.pdf").into(),
        // Only the document's name, or nothing.
        _ if location.is_empty() || location != issue.display_location() => lang.text("the.validator.reported.no.element.for.this").into(),
        _ if location.starts_with('/') => lang.text("the.element.was.not.found.in.the").to_string(),
        _ => lang.format("the.validator.reported.format", &[location]),
    };
    lang.format("no.place.in.the.xml.format", &[&reason])
}

/// All a card shows of finding `i`.
fn finding_view(lang: Language, d: &Document, i: usize) -> Option<FindingView> {
    let findings = d.findings()?;
    let (f, issue) = (findings.items.get(i)?, findings.issue(i));
    let (listed, has_place) = (d.listed(), d.place_of(i).is_some());
    let (at, count) = (i.saturating_sub(listed.start) + 1, listed.len());
    let error = f.level == Level::Error;
    let severity = lang.text(if error { "error" } else { "warning" });
    let set = f.set.label(lang);
    let kind = format!("{severity} · {set}");
    let kind = if d.check() == Check::Current { kind } else { lang.format("out.of.date.the.element.may.have.format", &[&kind]) };

    let named = elements::named(&issue.code, &issue.message);
    let target = Target::of(issue);
    let term = named.or(target.as_ref().and_then(|t| t.term)).map(|t| t.label(lang)).unwrap_or_default();
    let missing = f.missing.as_ref().and_then(|_| Source::new(d.view.buffer.text()).find(issue));
    let crumbs = missing.map(|m| m.short_path().replace(" / ", " › ")).or_else(|| target.map(|t| t.breadcrumb)).unwrap_or_default();
    let crumbs = if term.is_empty() && crumbs.is_empty() { lang.text("no.element.reported").into() } else { crumbs };

    let (engine, role) = (engine(lang, issue.layer), role(lang, &issue.details.role));
    // A test that is only "false" says nothing.
    let test = Some(issue.details.test.trim()).filter(|t| !t.eq_ignore_ascii_case("false")).unwrap_or_default();
    let facts = [
        ("validator.test", test, true),
        ("layer.engine", engine, false),
        ("rule.artefact", &issue.artefact, true),
        ("context", &issue.display_location(), true),
        ("source.document", &issue.details.source_location, true),
        ("validator.flag.role", &role, false),
    ];
    let facts = facts.into_iter().filter(|(_, value, _)| !value.trim().is_empty());
    let facts: Vec<FindingFact> = facts.map(|(key, value, mono)| FindingFact { name: lang.text(key).into(), value: value.trim().into(), mono }).collect();
    let is_ctc = d.rules().profile == fakt_core::validate::ValidationProfile::FranceCtc;
    let note =
        if findings.rules_not_run && issue.code == XSD_CODE { lang.text(if is_ctc { "rules.not.run.ctc" } else { "rules.not.run.business" }) } else { "" };
    Some(FindingView {
        code: (&*issue.code).into(),
        error,
        kind: kind.into(),
        position: slint::format!("{at} / {count}"),
        message: (&*f.message).into(),
        label: lang.format("finding.accessible", &[severity, &issue.code, set, &at.to_string(), &count.to_string(), &f.message]).into(),
        term: term.into(),
        missing: f.missing.is_some(),
        crumbs: crumbs.into(),
        place: issue.display_location().as_str().into(),
        guidance: issue.guidance.trim().into(),
        no_place: if has_place { SharedString::default() } else { why_no_place(lang, issue).into() },
        note: note.into(),
        summary: [issue.artefact.trim(), engine, &role].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ").into(),
        facts: ModelRc::new(VecModel::from(facts)),
    })
}
