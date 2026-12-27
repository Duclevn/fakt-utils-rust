//! `PhloxTemplate` and `PhloxInvoiceMustacheContext`: preprocesses a phlox template (comments,
//! labels, presence checks) and substitutes an invoice into it, giving the Markdown that phlox
//! lays out.

use std::borrow::Cow;

use crate::format::{self, DateStyle, Locale, Names};
use crate::decimal::Decimal;
use crate::model::{Kind, Obj, Value};
use crate::mustache::{Fetched, Resolver, Template};
use crate::registry;

pub const SENTINEL_MARKER: char = '\u{FDD0}';
const DOT_PLACEHOLDER: char = '§';
const PRESENCE_PREFIX: &str = "¤PRESENT¤";
const SECTION_PREFIX: &str = "¤SECTION¤";
const PARENT_PREFIX: &str = "..";
const LOOP_NAME_PREFIX: &str = "-";

fn sentinel(body: &str) -> String {
    format!("{SENTINEL_MARKER}PHLOX:{body}{SENTINEL_MARKER}")
}

/// A template, preprocessed and compiled.
pub struct PhloxTemplate {
    template: Template,
    locale: Locale,
    names: Option<&'static Names>,
}

impl PhloxTemplate {
    /// `localize`: strips comments, bakes `{{label:...}}`, encodes presence checks and compiles.
    pub fn new(source: &str, locale: Locale) -> Result<PhloxTemplate, String> {
        PhloxTemplate::with_names(source, locale, None)
    }

    /// With names that come before phlox's own when an invoice is substituted (`setLabelResolver`).
    pub fn with_names(source: &str, locale: Locale, names: Option<&'static Names>) -> Result<PhloxTemplate, String> {
        let baked = preprocess(source, locale);
        let template = Template::compile(&baked).map_err(|e| e.to_string())?;
        Ok(PhloxTemplate { template, locale, names })
    }

    /// `renderSubstituted`: the Markdown of an invoice.
    pub fn render_substituted(&self, invoice: &Obj) -> String {
        let env = Env { invoice, locale: self.locale, names: self.names };
        self.template.execute(Data::Root, &env)
    }
}

/// A context of the Mustache stack.
#[derive(Clone)]
pub enum Data<'a> {
    /// The invoice the template is executed on.
    Root,
    V(Cow<'a, Value>),
    S(String),
}

struct Env<'a> {
    invoice: &'a Obj,
    locale: Locale,
    names: Option<&'static Names>,
}

impl<'a> Env<'a> {
    fn label(&self, key: &str) -> String {
        self.names.and_then(|n| (n.label)(key)).map_or_else(|| format::label(key, self.locale), str::to_string)
    }

    fn code_label(&self, list: &str, code: &str) -> String {
        self.names.and_then(|n| (n.code)(list, code)).map_or_else(|| format::code_label(list, code, self.locale), str::to_string)
    }

    fn is_root(&self, ctx: &Data<'a>) -> bool {
        matches!(ctx, Data::Root)
    }

    /// `PhloxModelRegistry.resolve` on a context.
    fn resolve_in(&self, ctx: &Data<'a>, name: &str) -> Option<Cow<'a, Value>> {
        match ctx {
            Data::Root => registry::resolve(self.invoice, name),
            Data::V(Cow::Borrowed(v)) => v.as_obj().and_then(|o| registry::resolve(o, name)),
            Data::V(Cow::Owned(v)) => {
                v.as_obj().and_then(|o| registry::resolve(o, name).map(|c| Cow::Owned(c.into_owned())))
            }
            Data::S(_) => None,
        }
    }

    fn resolve_value(&self, v: &Cow<'a, Value>, name: &str) -> Option<Cow<'a, Value>> {
        match v {
            Cow::Borrowed(v) => v.as_obj().and_then(|o| registry::resolve(o, name)),
            Cow::Owned(v) => v.as_obj().and_then(|o| registry::resolve(o, name).map(|c| Cow::Owned(c.into_owned()))),
        }
    }

    fn walk_dotted_path(&self, ctx: &Data<'a>, head: &str) -> Option<Cow<'a, Value>> {
        let mut parts = head.split('.');
        let mut cur = self.resolve_in(ctx, parts.next().unwrap_or(""))?;
        for seg in parts {
            cur = self.resolve_value(&cur, seg)?;
        }
        Some(cur)
    }

    fn derived(&self, name: &str) -> Option<Value> {
        let inv = self.invoice;
        Some(match name {
            "logo" => Value::Bool(false),
            "is_credit_note" => Value::Bool(is_credit_note(inv)),
            "is_invoice" => Value::Bool(!is_credit_note(inv)),
            "references_present" => Value::Bool(references_present(inv)),
            "line_extras_present" => Value::Bool(line_extras_present(inv)),
            "line_allowances_present" => Value::Bool(inv.list("lines").iter().any(|l| has_list(l, "allowances"))),
            "line_charges_present" => Value::Bool(inv.list("lines").iter().any(|l| has_list(l, "charges"))),
            _ => return None,
        })
    }

    /// `_walkPath`, for presence checks.
    fn walk_path(&self, ctx: &Data<'a>, path: &str) -> Option<Cow<'a, Value>> {
        let mut cur: Option<Cow<'a, Value>> = None;
        for (i, seg) in path.split('.').enumerate() {
            if i > 0 && cur.is_none() {
                return None;
            }
            if let Some(v) = self.derived(seg) {
                return Some(Cow::Owned(v));
            }
            if seg == "epc_payload" {
                return epc_payload(self.invoice).map(|s| Cow::Owned(Value::Str(s)));
            }
            cur = if i == 0 { self.resolve_in(ctx, seg) } else { self.resolve_value(cur.as_ref().unwrap(), seg) };
        }
        cur
    }

    fn currency(&self) -> Option<&str> {
        self.invoice.str("currency")
    }

    fn render_leaf(&self, v: &Value) -> String {
        match v {
            Value::Str(s) => escape_markdown(s),
            Value::Obj(o) if o.kind == Kind::AdditionalTerm => {
                let tv = o.get("value");
                match tv {
                    Some(Value::Date(_)) => self.render_leaf(tv.unwrap()),
                    Some(Value::Obj(i)) if i.kind == Kind::Identifier => self.render_leaf(tv.unwrap()),
                    _ => escape_markdown(&self.additional_term_text(o)),
                }
            }
            Value::Obj(o) if o.kind == Kind::Identifier => {
                let Some(val) = o.str("value").filter(|s| !s.is_empty()) else { return String::new() };
                match o.str("schemeID").filter(|s| !s.is_empty()) {
                    Some(s) => escape_markdown(&format!("{s}:{val}")),
                    None => escape_markdown(val),
                }
            }
            Value::Date(d) => format::date(d, DateStyle::Medium, self.locale),
            Value::Dec(d) => d.to_plain_string(),
            other => escape_markdown(&to_java_string(other)),
        }
    }

    fn additional_term_text(&self, term: &Obj) -> String {
        let value = term.get("value");
        match value {
            Some(Value::Dec(a)) => format::amount(a, self.currency(), self.locale),
            Some(Value::Obj(a)) if a.kind == Kind::PostalAddress => {
                let address = registry::format_address(a).unwrap_or_default();
                match a.str("countryCode") {
                    None => address,
                    Some(cc) => {
                        let country = self.code_label("country", cc);
                        if address.is_empty() { country } else { format!("{address}, {country}") }
                    }
                }
            }
            Some(v) => match term.str("codeList") {
                Some(list) => self.code_label(list, &to_java_string(v)),
                None => to_java_string(v),
            },
            None => String::new(),
        }
    }

    fn apply_one(&self, value: Option<&Value>, name: &str, arg: Option<&str>) -> String {
        let Some(value) = value else { return String::new() };
        match name {
            "raw" => to_java_string(value),
            "url" => percent_encode(&remove_sentinel_marker(&url_text(value, self.locale))),
            "codespan" => code_span(&remove_sentinel_marker(&url_text(value, self.locale))),
            "label" => self.label(&to_java_string(value)),
            "amount" => match value {
                Value::Dec(a) => {
                    let bt = arg.filter(|a| !a.is_empty()).unwrap_or("BT-5");
                    let currency = match bt {
                        "BT-5" => self.invoice.str("currency"),
                        "BT-6" => self.invoice.str("vatAccountingCurrency"),
                        _ => None,
                    };
                    format::amount(a, currency, self.locale)
                }
                other => to_java_string(other),
            },
            "percent" => match value {
                Value::Dec(r) => format::percent(r, self.locale),
                other => to_java_string(other),
            },
            "date" => match value {
                Value::Date(d) => format::date(d, arg.map(DateStyle::parse).unwrap_or(DateStyle::Medium), self.locale),
                other => to_java_string(other),
            },
            "code" => match arg {
                None => to_java_string(value),
                Some(list) => self.code_label(list, &to_java_string(value)),
            },
            "upper" => to_java_string(value).to_uppercase(),
            "lower" => to_java_string(value).to_lowercase(),
            "title" => title_case(&to_java_string(value)),
            _ => String::new(),
        }
    }

    fn apply_modifiers(&self, value: &Value, modifiers: &[String]) -> String {
        let mut cur: Option<Value> = Some(match value {
            Value::Str(s) => Value::Str(remove_sentinel_marker(s)),
            other => other.clone(),
        });
        let mut raw = false;
        for m in modifiers {
            let (name, arg) = match m.find(':') {
                Some(i) => (&m[..i], Some(&m[i + 1..])),
                None => (m.as_str(), None),
            };
            raw |= matches!(name, "raw" | "url" | "codespan");
            cur = Some(Value::Str(self.apply_one(cur.as_ref(), name, arg)));
        }
        let s = cur.map(|v| to_java_string(&v)).unwrap_or_default();
        if raw { remove_sentinel_marker(&s) } else { escape_markdown(&s) }
    }

    /// `resolveName`.
    fn resolve_name(&self, ctx: &Data<'a>, raw: &str) -> Fetched<Data<'a>> {
        if let Some(rest) = raw.strip_prefix(PRESENCE_PREFIX) {
            let path = rest.replace(DOT_PLACEHOLDER, ".");
            return Fetched::Bool(is_truthy(self.walk_path(ctx, &path).as_deref()));
        }
        let section = raw.starts_with(SECTION_PREFIX);
        let name = if section { raw[SECTION_PREFIX.len()..].replace(DOT_PLACEHOLDER, ".") } else { raw.to_string() };
        let parts: Vec<String> = name.split('|').map(|p| p.trim_matches(|c: char| c <= ' ').to_string()).collect();
        let head = parts[0].as_str();
        let modifiers = &parts[1..];
        for (prefix, kind) in [("class:", "CLASS="), ("group:", "GROUP="), ("row:", "ROW=")] {
            if let Some(v) = head.strip_prefix(prefix) {
                return Fetched::Str(sentinel(&format!("{kind}{v}")));
            }
        }
        if head.starts_with("color:") {
            return Fetched::Str(sentinel(&format!("COLOR={}", head.get("color:#".len()..).unwrap_or(""))));
        }
        if head.starts_with("bg:") {
            return Fetched::Str(sentinel(&format!("BG={}", head.get("bg:#".len()..).unwrap_or(""))));
        }
        let fixed = match head {
            "end" => Some("END"),
            "header" => Some("HEADER"),
            "footer" => Some("FOOTER"),
            "page" => Some("PAGE"),
            "pages" => Some("PAGES"),
            "endcolor" => Some("ENDCOLOR"),
            "endbg" => Some("ENDBG"),
            "pagebreak" => Some("PAGEBREAK"),
            _ => None,
        };
        if let Some(f) = fixed {
            return Fetched::Str(sentinel(f));
        }
        if let Some(Value::Bool(b)) = self.derived(head) {
            return Fetched::Bool(b);
        }
        let value = if head == "epc_payload" {
            epc_payload(self.invoice).map(|s| Cow::Owned(Value::Str(s)))
        } else {
            self.walk_dotted_path(ctx, head)
        };
        let Some(value) = value else { return Fetched::Null };
        if let Value::List(_) = value.as_ref() {
            return Fetched::List(match value {
                Cow::Borrowed(Value::List(items)) => items.iter().map(|i| Data::V(Cow::Borrowed(i))).collect(),
                Cow::Owned(Value::List(items)) => items.into_iter().map(|i| Data::V(Cow::Owned(i))).collect(),
                _ => unreachable!(),
            });
        }
        if section
            && modifiers.is_empty()
            && let Value::Obj(o) = value.as_ref()
            && registry::knows(o.kind)
        {
            return if registry::is_empty_recursive(Some(value.as_ref())) {
                Fetched::Null
            } else {
                Fetched::Data(Data::V(value))
            };
        }
        if modifiers.is_empty() {
            return Fetched::Str(self.render_leaf(value.as_ref()));
        }
        Fetched::Str(self.apply_modifiers(value.as_ref(), modifiers))
    }
}

impl<'a> Resolver<Data<'a>> for Env<'a> {
    fn fetch(&self, ctx: &Data<'a>, name: &str) -> Fetched<Data<'a>> {
        if let Some(rest) = name.strip_prefix(PARENT_PREFIX) {
            let r = self.resolve_name(ctx, rest);
            if matches!(r, Fetched::Null) && !self.is_root(ctx) && !is_invoice_ctx(ctx) {
                return Fetched::NotFound;
            }
            return r;
        }
        self.resolve_name(ctx, name)
    }

    fn string_data(&self, s: String) -> Data<'a> {
        Data::S(s)
    }
}

fn is_invoice_ctx(ctx: &Data<'_>) -> bool {
    matches!(ctx, Data::Root) || matches!(ctx, Data::V(v) if matches!(v.as_ref(), Value::Obj(o) if o.kind == Kind::Invoice))
}

fn is_truthy(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Bool(b)) => *b,
        other => !registry::is_empty_recursive(other),
    }
}

fn has_list(line: &Value, name: &str) -> bool {
    line.as_obj().is_some_and(|l| !l.list(name).is_empty())
}

fn not_empty(s: Option<&str>) -> bool {
    s.is_some_and(|s| !s.is_empty())
}

fn is_credit_note(inv: &Obj) -> bool {
    inv.get("kind").is_some_and(|k| matches!(k, Value::Str(s) if s == "CREDIT_NOTE"))
}

fn references_present(inv: &Obj) -> bool {
    for f in [
        "projectReference",
        "contractReference",
        "purchaseOrderReference",
        "salesOrderReference",
        "receivingAdviceReference",
        "despatchAdviceReference",
        "tenderOrLotReference",
        "deliveryNoteReference",
        "buyerAccountingReference",
        "projectName",
    ] {
        if not_empty(inv.str(f)) {
            return true;
        }
    }
    if !inv.list("additionalTerms").is_empty() {
        return true;
    }
    if inv.obj("invoicedObjectIdentifier").is_some_and(|o| not_empty(o.str("value"))) {
        return true;
    }
    !inv.list("precedingInvoiceRefs").is_empty()
}

fn line_extras_present(inv: &Obj) -> bool {
    for line in inv.list("lines") {
        let Some(l) = line.as_obj() else { continue };
        if not_empty(l.str("note"))
            || not_empty(l.str("purchaseOrderLineRef"))
            || not_empty(l.str("accountingCost"))
            || l.has("period")
            || !l.list("additionalTerms").is_empty()
        {
            return true;
        }
        if l.obj("objectIdentifier").is_some_and(|o| not_empty(o.str("value"))) {
            return true;
        }
        for f in [
            "purchaseOrderReference",
            "salesOrderReference",
            "salesOrderLineReference",
            "despatchAdviceReference",
            "despatchAdviceLineReference",
            "receivingAdviceReference",
            "receivingAdviceLineReference",
            "deliveryNoteReference",
            "deliveryNoteLineReference",
        ] {
            if not_empty(l.str(f)) {
                return true;
            }
        }
        if l.has("delivery") || !l.list("precedingInvoiceRefs").is_empty() {
            return true;
        }
        if l.obj("item").is_some_and(|i| not_empty(i.str("goodsServicesCode"))) {
            return true;
        }
        if l.obj("lineVat")
            .is_some_and(|v| not_empty(v.str("exemptionReasonText")) || not_empty(v.str("exemptionReasonCode")))
        {
            return true;
        }
    }
    false
}

/// A value's `toString ()`.
pub fn to_java_string(v: &Value) -> String {
    match v {
        Value::Str(s) => s.clone(),
        Value::Dec(d) => d.to_plain_string(),
        Value::Date(d) => d.to_string(),
        Value::Time(t) => t.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Bytes(_) => "[B".to_string(),
        Value::Obj(o) => format!("{:?}", o.kind),
        Value::List(l) => format!("[{}]", l.iter().map(to_java_string).collect::<Vec<_>>().join(", ")),
    }
}

fn url_text(v: &Value, locale: Locale) -> String {
    match v {
        Value::Obj(o) if o.kind == Kind::Identifier => o.str("value").unwrap_or("").to_string(),
        Value::Date(d) => format::date(d, DateStyle::Medium, locale),
        Value::Dec(d) => d.to_plain_string(),
        other => to_java_string(other),
    }
}

fn remove_sentinel_marker(s: &str) -> String {
    s.chars().filter(|c| *c != SENTINEL_MARKER).collect()
}

/// `_escapeMarkdown`.
pub fn escape_markdown(raw: &str) -> String {
    let value: Vec<char> = remove_sentinel_marker(raw).chars().collect();
    let n = value.len();
    let mut out = String::with_capacity(n + 8);
    let mut start = 0;
    while start < n && matches!(value[start], ' ' | '\t' | '\r' | '\n') {
        start += 1;
    }
    let mut line_start = true;
    let mut digits_from_line_start = false;
    let mut i = start;
    while i < n {
        let c = value[i];
        if line_start && (c == ' ' || c == '\t') {
            out.push(c);
            i += 1;
            continue;
        }
        let at_line_start = line_start;
        let digits_before = digits_from_line_start;
        line_start = false;
        digits_from_line_start = format::is_decimal_digit(c) && (at_line_start || digits_before);
        match c {
            '\r' => {
                if i + 1 < n && value[i + 1] == '\n' {
                    i += 1;
                }
                out.push_str("<br>");
                line_start = true;
            }
            '\n' => {
                out.push_str("<br>");
                line_start = true;
            }
            '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '|' | '~' | '&' | '(' | ')' => {
                out.push('\\');
                out.push(c);
            }
            '#' | '+' | '-' | '=' => {
                if at_line_start {
                    out.push('\\');
                }
                out.push(c);
            }
            '.' => {
                if digits_before && (i + 1 == n || value[i + 1] == ' ' || value[i + 1] == '\t') {
                    out.push('\\');
                }
                out.push(c);
            }
            _ => out.push(c),
        }
        i += 1;
    }
    out
}

fn title_case(s: &str) -> String {
    let mut out = String::new();
    let mut at_start = true;
    for c in s.chars() {
        if c.is_whitespace() {
            out.push(c);
            at_start = true;
        } else {
            let mapped = if at_start { c.to_uppercase().next() } else { c.to_lowercase().next() };
            out.push(mapped.unwrap_or(c));
            at_start = false;
        }
    }
    out
}

fn percent_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        let c = b as char;
        if c.is_ascii_alphanumeric() || "-._~".contains(c) {
            out.push(c);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn code_span(raw: &str) -> String {
    let text = raw.replace("\r\n", " ").replace(['\r', '\n'], " ");
    if text.is_empty() {
        return String::new();
    }
    let mut longest = 0;
    let mut run = 0;
    for c in text.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    let delim = "`".repeat(longest + 1);
    let pad = text.starts_with('`') || text.ends_with('`');
    let p = if pad { " " } else { "" };
    format!("{delim}{p}{text}{p}{delim}")
}

// ---------------------------------------------------------------------------------------------
// Preprocessing

fn is_line_terminator(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{0085}' | '\u{2028}' | '\u{2029}')
}

/// `stripComments`: `{{!...\n  }}` blocks, then `{{!...}}` on one line.
pub fn strip_comments(source: &str) -> String {
    let chars: Vec<char> = source.chars().collect();
    // BLOCK_COMMENT: \{\{!.*?\n[ \t]*\}\} (DOTALL)
    let mut out = Vec::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i..].starts_with(&['{', '{', '!']) {
            let mut end = None;
            let mut p = i + 3;
            while p < chars.len() {
                if chars[p] == '\n' {
                    let mut q = p + 1;
                    while q < chars.len() && (chars[q] == ' ' || chars[q] == '\t') {
                        q += 1;
                    }
                    if chars[q..].starts_with(&['}', '}']) {
                        end = Some(q + 2);
                        break;
                    }
                }
                p += 1;
            }
            if let Some(e) = end {
                i = e;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    // INLINE_COMMENT: \{\{!.*?\}\}
    let chars = out;
    let mut out = String::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i..].starts_with(&['{', '{', '!']) {
            let mut p = i + 3;
            let mut end = None;
            while p < chars.len() && !is_line_terminator(chars[p]) {
                if chars[p..].starts_with(&['}', '}']) {
                    end = Some(p + 2);
                    break;
                }
                p += 1;
            }
            if let Some(e) = end {
                i = e;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn is_java_regex_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\u{000B}' | '\u{000C}' | '\r')
}

/// `_bakeLabels`: `{{label:KEY}}` becomes the label text.
fn bake_labels(source: &str, locale: Locale) -> String {
    let chars: Vec<char> = source.chars().collect();
    let mut out = String::with_capacity(source.len());
    let mut i = 0;
    'outer: while i < chars.len() {
        if chars[i..].starts_with(&['{', '{']) {
            let mut p = i + 2;
            while p < chars.len() && is_java_regex_space(chars[p]) {
                p += 1;
            }
            if chars[p..].starts_with(&['l', 'a', 'b', 'e', 'l', ':']) {
                let key_start = p + 6;
                let mut q = key_start;
                while q < chars.len() && chars[q] != '}' && chars[q] != '|' && !is_java_regex_space(chars[q]) {
                    q += 1;
                }
                if q > key_start {
                    let mut r = q;
                    while r < chars.len() && is_java_regex_space(chars[r]) {
                        r += 1;
                    }
                    if chars[r..].starts_with(&['}', '}']) {
                        let key: String = chars[key_start..q].iter().collect();
                        out.push_str(&format::label(&key, locale));
                        i = r + 2;
                        continue 'outer;
                    }
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn encode_section_name(name: &str) -> String {
    if name.starts_with(LOOP_NAME_PREFIX) {
        return name.to_string();
    }
    let (parent, path) = match name.strip_prefix(PARENT_PREFIX) {
        Some(p) => (true, p),
        None => (false, name),
    };
    let encoded = format!("{SECTION_PREFIX}{}", path.replace('.', &DOT_PLACEHOLDER.to_string()));
    if parent { format!("{PARENT_PREFIX}{encoded}") } else { encoded }
}

fn java_trim(s: &str) -> &str {
    s.trim_matches(|c: char| c <= ' ')
}

/// `_encodePresenceChecks`: `{{?name}}` becomes a section on a presence flag, and the names of
/// sections are encoded so that JMustache does not split them at dots.
fn encode_presence_checks(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut stack: Vec<String> = Vec::new();
    let mut i = 0;
    let bytes = source;
    while i < bytes.len() {
        if bytes[i..].starts_with("{{") {
            let Some(rel) = bytes[i + 2..].find("}}") else {
                out.push_str(&bytes[i..]);
                break;
            };
            let end = i + 2 + rel;
            let inside = java_trim(&bytes[i + 2..end]);
            if inside.starts_with('!') {
                out.push_str(&bytes[i..end + 2]);
                i = end + 2;
                continue;
            }
            if let Some(op) = inside.chars().next()
                && matches!(op, '?' | '#' | '^' | '/')
            {
                let name = java_trim(&inside[1..]);
                match op {
                    '?' => {
                        let encoded = format!("{PRESENCE_PREFIX}{}", name.replace('.', &DOT_PLACEHOLDER.to_string()));
                        out.push_str(&format!("{{{{#{encoded}}}}}"));
                        stack.push(encoded);
                    }
                    '#' | '^' => {
                        let encoded = encode_section_name(name);
                        out.push_str(&format!("{{{{{op}{encoded}}}}}"));
                        stack.push(encoded);
                    }
                    _ => {
                        let open = stack.pop().unwrap_or_else(|| name.to_string());
                        out.push_str(&format!("{{{{/{open}}}}}"));
                    }
                }
                i = end + 2;
                continue;
            }
            out.push_str(&bytes[i..end + 2]);
            i = end + 2;
        } else {
            let c = bytes[i..].chars().next().unwrap();
            out.push(c);
            i += c.len_utf8();
        }
    }
    out
}

/// `PhloxInvoiceMustacheContext.preprocess`.
pub fn preprocess(source: &str, locale: Locale) -> String {
    encode_presence_checks(&bake_labels(&strip_comments(source), locale))
}

// ---------------------------------------------------------------------------------------------
// PhloxEpcPayload

fn is_epc_whitespace(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\u{000B}' | '\u{000C}' | '\r')
}

fn single_line(text: Option<&str>) -> String {
    let Some(t) = text else { return String::new() };
    let stripped: Vec<char> = t.trim_matches(java_compat::is_whitespace).chars().collect();
    let n = stripped.len();
    let mut out = String::new();
    let mut i = 0;
    while i < n {
        let run_start = i;
        let mut line_break = false;
        while i < n && is_epc_whitespace(stripped[i]) {
            line_break |= stripped[i] == '\r' || stripped[i] == '\n';
            i += 1;
        }
        if line_break {
            out.push(' ');
        } else {
            out.extend(&stripped[run_start..i]);
        }
        if i < n {
            out.push(stripped[i]);
            i += 1;
        }
    }
    out
}

fn compact(text: Option<&str>) -> String {
    text.unwrap_or("").chars().filter(|c| !is_java_regex_space(*c)).collect::<String>().to_uppercase()
}

fn matches_iban(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 5
        && b.len() <= 34
        && b[..2].iter().all(u8::is_ascii_uppercase)
        && b[2..4].iter().all(u8::is_ascii_digit)
        && b[4..].iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

fn matches_bic(s: &str) -> bool {
    (s.len() == 8 || s.len() == 11) && s.bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

fn matches_rf(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 5
        && b.len() <= 25
        && b.starts_with(b"RF")
        && b[2..4].iter().all(u8::is_ascii_digit)
        && b[4..].iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// `PhloxEpcPayload.getPayload`: the EPC QR code payload of a euro credit transfer.
pub fn epc_payload(inv: &Obj) -> Option<String> {
    let payment = inv.obj("paymentInstructions")?;
    if is_credit_note(inv) || inv.str("currency") != Some("EUR") {
        return None;
    }
    let account = payment
        .list("creditTransfers")
        .iter()
        .filter_map(Value::as_obj)
        .find(|a| matches!(a.str("paymentMeansCode"), Some("30") | Some("58")))?;
    let iban = compact(account.str("accountIdentifier"));
    if !matches_iban(&iban) {
        return None;
    }
    let amount = {
        let a = inv.obj("documentTotals")?.dec("payableAmount")?;
        let (min, max) = (Decimal::parse("0.01")?, Decimal::parse("999999999.99")?);
        if a.compare(&min).is_lt() || a.compare(&max).is_gt() || a.needed_scale() > 2 {
            return None;
        }
        let (whole, cents) = a.digits(2);
        format!("EUR{whole}.{cents}")
    };
    let mut name = single_line(account.str("accountName"));
    if name.is_empty()
        && let Some(p) = inv.obj("payee")
    {
        name = single_line(p.str("name"));
    }
    if name.is_empty() {
        name = single_line(inv.obj("seller").and_then(|s| s.str("name")));
    }
    if name.is_empty() || utf16_len(&name) > 70 {
        return None;
    }
    let bic = compact(account.str("serviceProviderID"));
    let mut structured = String::new();
    let mut unstructured = single_line(payment.str("remittanceInformation"));
    if matches_rf(&compact(Some(&unstructured))) {
        structured = compact(Some(&unstructured));
        unstructured = String::new();
    } else if utf16_len(&unstructured) > 140 {
        let units: Vec<u16> = unstructured.encode_utf16().take(140).collect();
        // Java writes the half of a character that the cut leaves as a question mark.
        unstructured = char::decode_utf16(units).map(|c| c.unwrap_or('?')).collect();
    }
    let mut sb = String::from("BCD\n002\n1\nSCT\n");
    if matches_bic(&bic) {
        sb.push_str(&bic);
    }
    sb.push('\n');
    sb.push_str(&name);
    sb.push('\n');
    sb.push_str(&iban);
    sb.push('\n');
    sb.push_str(&amount);
    if !structured.is_empty() || !unstructured.is_empty() {
        sb.push_str("\n\n");
        sb.push_str(&structured);
    }
    if !unstructured.is_empty() {
        sb.push('\n');
        sb.push_str(&unstructured);
    }
    (sb.len() <= 331).then_some(sb)
}
