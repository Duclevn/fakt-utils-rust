//! Validating, and what it found.

use crate::app::App;
use crate::{FindingRow, FindingView, clipboard, words};
use fakt_app::{Check, Document, Finding, Showing};
use fakt_editor::Level;
use slint::{ComponentHandle, Model, ModelRc, ModelTracker, SharedString};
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
    pause: slint::Timer,
    glance: slint::Timer,
}

/// The findings as the list shows them. A large invoice has thousands; only rows in sight are made.
struct FindingRows(Vec<Finding>);

impl Model for FindingRows {
    type Data = FindingRow;
    fn row_count(&self) -> usize {
        self.0.len()
    }
    fn row_data(&self, row: usize) -> Option<FindingRow> {
        let f = self.0.get(row)?;
        Some(FindingRow {
            error: f.level == Level::Error,
            code: (&*f.code).into(),
            message: (&*f.message).into(),
            element: if f.element.is_empty() { "—".into() } else { (&*f.element).into() },
            line: f.line.map(|n| slint::format!("Ln {n}")).unwrap_or_default(),
        })
    }
    fn model_tracker(&self) -> &dyn ModelTracker {
        // A new validation makes a new model.
        &()
    }
}

impl App {
    /// Validates again once the user pauses, where that is due.
    pub fn validate_soon(self: &std::rc::Rc<Self>) {
        let state = &*self.state.borrow();
        if !state.session.is_validation_due() {
            return state.validating.pause.stop();
        }
        let weak = std::rc::Rc::downgrade(self);
        let pause = (state.validating.took / 2).clamp(PAUSE, LONGEST_PAUSE);
        state.validating.pause.start(slint::TimerMode::SingleShot, pause, move || {
            if let Some(app) = weak.upgrade() {
                app.validate(false);
            }
        });
    }

    /// Reads the invoice's profile and kind again once the user pauses.
    pub fn analyze_soon(self: &std::rc::Rc<Self>) {
        let state = &*self.state.borrow();
        if !state.session.is_analysis_due() {
            return state.validating.glance.stop();
        }
        let weak = std::rc::Rc::downgrade(self);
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
                let any = state.session.document().and_then(Document::findings).is_some_and(|f| !f.items.is_empty());
                self.ui.set_drawer_open(any || self.ui.get_drawer_open());
            }
        }
        self.refresh();
    }

    pub fn validated(&self) {
        {
            let state = &mut *self.state.borrow_mut();
            let any = state.session.document().and_then(Document::findings).is_some_and(|f| !f.items.is_empty());
            let v = &mut state.validating;
            v.took = v.started.take().map_or(v.took, |s| s.elapsed());
            #[cfg(feature = "drive")]
            crate::drive::say(&format!("validated in {} ms", v.took.as_millis()));
            if std::mem::take(&mut v.asked) && any {
                self.ui.set_drawer_open(true);
            }
        }
        self.show_findings();
        self.refresh();
    }

    /// Shows the document's findings in the list. The card goes on with the same finding as these have it,
    /// or goes away with it.
    pub fn show_findings(&self) {
        let state = &mut *self.state.borrow_mut();
        let document = state.session.document();
        let items = document.and_then(Document::findings).map(|f| f.items.clone()).unwrap_or_default();
        if state.card {
            let same = document.and_then(|d| d.selected().map(|i| (i, d.place_of(i).is_some())));
            match same.and_then(|(i, has_place)| Some((i, items.get(i)?, has_place))) {
                Some((i, f, has_place)) => self.ui.set_finding(finding_view(f, i, items.len(), has_place)),
                None => state.card = false,
            }
        }
        self.ui.set_findings(ModelRc::new(FindingRows(items)));
    }

    /// Nothing is known about the document shown now.
    pub fn forget_validation(&self) {
        let v = &mut self.state.borrow_mut().validating;
        v.pause.stop();
        *v = Validating::default();
    }

    /// Goes to a finding: its card, over its place in the XML.
    pub fn show_finding(&self, i: Option<usize>) {
        self.uncover();
        {
            let state = &mut *self.state.borrow_mut();
            let Some(d) = state.session.document_mut().filter(|d| !d.view.is_composing()) else { return };
            let has_place = d.select(i);
            let Some((i, f)) = d.selected().and_then(|i| Some((i, d.findings()?.items.get(i)?))) else { return };
            let count = d.findings().map_or(0, |f| f.items.len());
            self.ui.set_finding(finding_view(f, i, count, has_place));
            state.card = true;
            d.showing = Showing::Xml;
            if has_place {
                // The card is as high as its text needs at this width.
                d.view.show_caret_with_room(&state.painter.font, 24., self.ui.get_finding_height() + 20.);
            }
            self.ui.invoke_show_finding(i as i32);
        }
        self.refresh();
        self.awake();
    }

    pub fn copy_finding(&self) {
        let text = self
            .with_document(|d| {
                let f = d.findings()?.items.get(d.selected()?)?;
                let lead = if d.check() == Check::Current { "" } else { words::OUT_OF_DATE };
                Some(format!("{lead}{}", f.to_text()))
            })
            .flatten();
        if let Some(text) = text
            && !clipboard::copy(self.ui.window(), &text)
        {
            self.ui.set_notice(words::NOT_COPIED.into());
        }
    }
}

fn finding_view(f: &Finding, i: usize, count: usize, has_place: bool) -> FindingView {
    let error = f.level == Level::Error;
    let role = match f.role.to_ascii_uppercase().as_str() {
        "ERROR" => words::ERROR,
        "WARN" | "WARNING" => words::WARNING,
        _ => &f.role,
    };
    let no_place = match (has_place, f.location.starts_with('/')) {
        (true, _) => "",
        (false, true) => words::NOT_IN_TEXT,
        (false, false) => words::NO_ELEMENT,
    };
    let short = |path: &str| path.rsplit('/').next().unwrap_or(path).to_string();
    FindingView {
        code: (&*f.code).into(),
        error,
        kind: slint::format!("{} · {}", if error { words::ERROR } else { words::WARNING }, f.set()),
        position: slint::format!("{} / {count}", i + 1),
        message: (&*f.message).into(),
        element: (&*f.element).into(),
        guidance: (&*f.guidance).into(),
        no_place: no_place.into(),
        summary: [short(&f.artefact).as_str(), role].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ").into(),
        // A test that is only "false" says nothing.
        test: if f.test.trim().eq_ignore_ascii_case("false") { SharedString::default() } else { (&*f.test).into() },
        context: (&*f.context).into(),
        artefact: (&*f.artefact).into(),
        source: (&*f.source).into(),
        role: role.into(),
    }
}
