//! The page that makes a test invoice. The rows on screen are not made anew while the user types in them:
//! only what is said about them changes.

use crate::app::App;
use crate::rows::fill;
use crate::{AboutFact, AdjustmentRow, AdjustmentState, FormField, LineRow, LineState, Page, TestInvoice as Global, TotalRow};
use fakt_core::test_invoice::{Country, MAX_ADJUSTMENTS, MAX_LINES};
use fakt_views::Language;
use fakt_views::test_invoice_view::{self, Form, Party, View};
use slint::{ComponentHandle, Model, SharedString};
use std::rc::Rc;

/// What the user typed. It stays when the page closes.
#[derive(Default)]
pub struct Typed {
    form: Form,
    view: Option<View>,
}

/// The fields as the window numbers them.
const PRECEDING: (i32, i32) = (3, 4);
const NUMBER: i32 = 1;
const DATE: i32 = 2;
fn line_field(line: usize, field: i32) -> i32 {
    100 + 10 * line as i32 + field
}
fn adjustment_field(i: usize) -> i32 {
    500 + i as i32
}

/// The first field in the page's order that has to be corrected.
fn first_wrong(v: &View) -> Option<i32> {
    let i = &v.invalid;
    let head = [(i.preceding_number, PRECEDING.0), (i.preceding_date, PRECEDING.1), (i.number, NUMBER), (i.issue_date, DATE)];
    let lines = i.lines.iter().enumerate().flat_map(|(n, l)| [(l.description, line_field(n, 0)), (l.quantity, line_field(n, 1)), (l.price, line_field(n, 2))]);
    let adjustments = i.adjustments.iter().enumerate().map(|(n, wrong)| (*wrong, adjustment_field(n)));
    head.into_iter().chain(lines).chain(adjustments).find(|(wrong, _)| *wrong).map(|(_, field)| field)
}

impl App {
    pub fn open_test_invoice(self: &Rc<Self>) {
        self.show_form();
        self.open_page(Page::TestInvoice);
        self.ui.set_status(self.language().text("new.test.invoice.is.open.esc.closes").into());
    }

    /// Shows the form in the language chosen now. What the user typed stays.
    pub fn translate_test_invoice(&self) {
        let was_shown = self.state.borrow_mut().typed.view.take().is_some();
        if was_shown {
            self.show_form();
        }
    }

    /// Shows all of it, also what the user just typed: a field that is made anew takes its text from here.
    fn show_form(&self) {
        let lang = self.language();
        let global = self.ui.global::<Global>();
        let typed = &mut self.state.borrow_mut().typed;
        let form = &typed.form;
        match &mut typed.view {
            Some(view) => view.refresh(lang, form),
            None => typed.view = Some(test_invoice_view::view(lang, form)),
        }
        let Some(v) = &typed.view else { return };
        let i = &v.invalid;
        show_choices(lang, &global, form, v);
        fill(global.get_processes(), v.processes.iter().map(|p| (&*p.1).into()).collect(), |m| global.set_processes(m));
        global.set_process(place(&v.processes, |p| p.0 == v.process));
        global.set_number_hint(v.number_hint.into());
        global.set_number_wrong(i.number);
        global.set_date_hint(v.date_hint.as_str().into());
        global.set_date_wrong(i.issue_date);
        global.set_preceding_number_wrong(i.preceding_number);
        global.set_preceding_date_wrong(i.preceding_date);
        let lines = i.lines.iter().zip(&v.line_amounts).map(|(l, amount)| LineState {
            amount: amount.into(),
            description: l.description,
            quantity: l.quantity,
            price: l.price,
        });
        fill(global.get_line_states(), lines.collect(), |m| global.set_line_states(m));
        let adjustments = i.adjustments.iter().zip(&v.adjustment_amounts).zip(&form.adjustments);
        let adjustments = adjustments.map(|((invalid, amount), a)| AdjustmentState { amount: amount.into(), invalid: *invalid, has_rate: a.target < 0 });
        fill(global.get_adjustment_states(), adjustments.collect(), |m| global.set_adjustment_states(m));
        let totals = v.totals.iter().map(|t| TotalRow { name: (&*t.name).into(), value: (&*t.value).into(), sum: t.sum });
        fill(global.get_totals(), totals.collect(), |m| global.set_totals(m));
        global.set_message(v.message.as_deref().unwrap_or_default().into());
        global.set_can_go(v.go_to_field && first_wrong(v).is_some());
        global.set_can_create(v.can_create());
    }

    pub fn change_form(&self, change: impl FnOnce(&mut Form)) {
        change(&mut self.state.borrow_mut().typed.form);
        self.show_form();
    }

    pub fn choose_country(&self, i: i32) {
        self.change_form(|f| {
            if let Some(country) = Country::ALL.get(i as usize) {
                f.change_country(*country);
            }
        });
    }
    pub fn choose_format(&self, i: i32) {
        self.change_form(|f| {
            if let Some(format) = f.country.formats().get(i as usize) {
                f.format = *format;
            }
        });
        self.keep_process();
    }
    pub fn choose_process(&self, i: i32) {
        let process = self.state.borrow().typed.view.as_ref().and_then(|v| v.processes.get(i as usize).map(|p| p.0));
        if let Some(process) = process {
            self.change_form(|f| f.process = process);
        }
    }
    pub fn choose_credit_note(&self, credit_note: bool) {
        self.change_form(|f| f.credit_note = credit_note);
        self.keep_process();
    }
    /// The process on screen is the one that counts: another format may not have the one chosen before.
    fn keep_process(&self) {
        let typed = &mut self.state.borrow_mut().typed;
        if let Some(v) = &typed.view {
            typed.form.process = v.process;
        }
    }

    pub fn form_edited(&self, field: FormField, text: &str) {
        self.change_form(|f| {
            let to = match field {
                FormField::Number => &mut f.number,
                FormField::IssueDate => &mut f.issue_date,
                FormField::PrecedingNumber => &mut f.preceding_number,
                FormField::PrecedingDate => &mut f.preceding_date,
            };
            *to = text.into();
        });
    }
    pub fn line_edited(&self, line: i32, field: i32, text: &str) {
        self.change_form(|f| {
            if let Some(line) = f.lines.get_mut(line as usize) {
                let to = match field {
                    0 => &mut line.description,
                    1 => &mut line.quantity,
                    _ => &mut line.price,
                };
                *to = text.into();
            }
        });
    }
    pub fn line_rate(&self, line: i32, rate: i32) {
        self.change_form(|f| {
            let rate = f.country.vat_rates().get(rate as usize).map(|r| r.to_plain_string());
            if let (Some(line), Some(rate)) = (f.lines.get_mut(line as usize), rate) {
                line.rate = rate;
            }
        });
    }
    pub fn add_line(&self) {
        let lang = self.language();
        let mut last = 0;
        self.change_form(|f| {
            f.add_line(lang);
            last = f.lines.len() - 1;
        });
        self.ui.global::<Global>().set_go(line_field(last, 0));
    }
    pub fn remove_line(&self, line: i32) {
        let mut next = 0;
        self.change_form(|f| {
            f.remove_line(line as usize);
            next = (line as usize).min(f.lines.len() - 1);
        });
        // The row that took its place, so that the keyboard is not lost with it.
        self.ui.global::<Global>().set_go(line_field(next, 0));
    }
    pub fn add_adjustment(&self, charge: bool) {
        let mut last = 0;
        self.change_form(|f| {
            f.add_adjustment(charge);
            last = f.adjustments.len().saturating_sub(1);
        });
        self.ui.global::<Global>().set_go(adjustment_field(last));
    }
    pub fn adjustment_edited(&self, i: i32, text: &str) {
        self.change_form(|f| {
            if let Some(a) = f.adjustments.get_mut(i as usize) {
                a.amount = text.into();
            }
        });
    }
    pub fn adjustment_target(&self, i: i32, target: i32) {
        self.change_form(|f| {
            let rate = f.lines.get((target - 1).max(0) as usize).map(|l| l.rate.clone());
            if let Some(a) = f.adjustments.get_mut(i as usize) {
                a.target = target - 1;
                if let Some(rate) = rate.filter(|_| target > 0) {
                    a.rate = rate;
                }
            }
        });
    }
    pub fn adjustment_rate(&self, i: i32, rate: i32) {
        self.change_form(|f| {
            let rate = f.country.vat_rates().get(rate as usize).map(|r| r.to_plain_string());
            if let (Some(a), Some(rate)) = (f.adjustments.get_mut(i as usize), rate) {
                a.rate = rate;
            }
        });
    }
    pub fn remove_adjustment(&self, i: i32) {
        let mut next = None;
        self.change_form(|f| {
            if (i as usize) < f.adjustments.len() {
                f.adjustments.remove(i as usize);
            }
            next = f.adjustments.len().checked_sub(1).map(|last| adjustment_field(last.min(i as usize)));
        });
        self.ui.global::<Global>().set_go(next.unwrap_or(line_field(0, 0)));
    }
    pub fn go_to_wrong_field(&self) {
        let field = self.state.borrow().typed.view.as_ref().and_then(first_wrong);
        self.ui.global::<Global>().set_go(field.unwrap_or(0));
    }

    /// Asks where the invoice goes, then makes it.
    pub fn create_test_invoice(self: &Rc<Self>) {
        let (name, filter, extension) = {
            let state = self.state.borrow();
            let Some(v) = state.typed.view.as_ref().filter(|v| v.can_create()) else { return };
            (v.default_name.clone(), v.filter_name.clone(), v.extension.trim_start_matches('.'))
        };
        let upper = extension.to_uppercase();
        let dialog = self.file_dialog().set_title(self.language().text("save.test.invoice")).add_filter(filter, &[extension, &upper]).set_file_name(name);
        self.choose(dialog.save_file(), move |app, chosen| {
            if let Some(path) = chosen {
                app.create_test_invoice_as(&path);
            }
        });
    }
    pub fn create_test_invoice_as(self: &Rc<Self>, path: &std::path::Path) {
        {
            let state = &mut *self.state.borrow_mut();
            let form = state.typed.form.clone();
            state.session.create_test_invoice(form, path);
        }
        self.refresh();
    }
    /// The next one is to have another number.
    pub fn number_test_invoice(&self) {
        self.change_form(|f| f.number = test_invoice_view::new_number());
    }
}

fn place<T>(of: &[T], is_it: impl Fn(&T) -> bool) -> i32 {
    of.iter().position(is_it).map_or(-1, |i| i as i32)
}

/// Fills the lists, the rows and the parties.
fn show_choices(lang: Language, g: &Global, form: &Form, v: &View) {
    let d = test_invoice_view::country_defaults(lang, form.country);
    let rate = |text: &str| place(&d.vat_rates, |r| r == text);
    fill(g.get_countries(), d.countries.iter().map(|c| c.1.into()).collect(), |m| g.set_countries(m));
    g.set_country(place(&d.countries, |c| c.0 == form.country));
    fill(g.get_formats(), d.formats.iter().map(|f| f.label().into()).collect(), |m| g.set_formats(m));
    g.set_format(place(d.formats, |f| *f == v.format));
    g.set_translated(lang != Language::En);
    g.set_note((&*d.note).into());
    g.set_credit_note(form.credit_note);
    g.set_number((&*form.number).into());
    g.set_issue_date((&*form.issue_date).into());
    g.set_preceding_number((&*form.preceding_number).into());
    g.set_preceding_date((&*form.preceding_date).into());
    g.set_currency(d.currency.into());
    fill(g.get_rates(), d.vat_rates.iter().map(|r| slint::format!("{r} %")).collect(), |m| g.set_rates(m));
    let targets =
        std::iter::once(lang.text("on.the.whole.invoice").into()).chain((1..=form.lines.len()).map(|n| lang.format("on.line", &[&n.to_string()]).into()));
    fill(g.get_targets(), targets.collect::<Vec<SharedString>>(), |m| g.set_targets(m));
    let lines = form.lines.iter().map(|l| LineRow {
        description: (&*l.description).into(),
        quantity: (&*l.quantity).into(),
        price: (&*l.price).into(),
        rate: rate(&l.rate),
    });
    let adjustments = form.adjustments.iter().map(|a| AdjustmentRow {
        kind: lang.text(if a.charge { "charge.label" } else { "discount.label" }).into(),
        target: a.target + 1,
        amount: (&*a.amount).into(),
        rate: rate(if a.target >= 0 { form.lines.get(a.target as usize).map_or("", |l| &l.rate) } else { &a.rate }),
    });
    // The states come first: a row that is there asks for its own at once.
    let empty = v.invalid.lines.iter().map(|_| LineState::default());
    if g.get_line_states().row_count() < form.lines.len() {
        fill(g.get_line_states(), empty.collect(), |m| g.set_line_states(m));
    }
    fill(g.get_lines(), lines.collect(), |m| g.set_lines(m));
    fill(g.get_adjustments(), adjustments.collect(), |m| g.set_adjustments(m));
    g.set_can_add_line(form.lines.len() < MAX_LINES);
    g.set_can_add_adjustment(form.adjustments.len() < MAX_ADJUSTMENTS);
    let facts = |p: &Party| p.facts.iter().map(|(name, text)| AboutFact { name: (*name).into(), text: (&**text).into() }).collect::<Vec<_>>();
    fill(g.get_seller(), facts(&d.parties[0]), |m| g.set_seller(m));
    fill(g.get_buyer(), facts(&d.parties[1]), |m| g.set_buyer(m));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn go_to_field_takes_the_first_one_on_the_page() {
        let wrong = |change: fn(&mut Form)| {
            let mut form = Form::default();
            change(&mut form);
            first_wrong(&test_invoice_view::view(Language::En, &form))
        };
        assert_eq!(wrong(|_| {}), None);
        assert_eq!(wrong(|f| f.lines[1].price = "x".into()), Some(112));
        assert_eq!(wrong(|f| (f.lines[0].quantity, f.issue_date) = ("".into(), "today".into())), Some(DATE));
        // Those of a credit note count only for one.
        assert_eq!(wrong(|f| f.preceding_number.clear()), None);
        assert_eq!(wrong(|f| (f.preceding_number, f.credit_note, f.number) = ("".into(), true, "".into())), Some(3));
        assert_eq!(
            wrong(|f| {
                f.add_adjustment(true);
                f.adjustments[0].amount = "-".into();
            }),
            Some(500)
        );
    }
}
