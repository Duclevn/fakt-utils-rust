//! A port of JMustache 1.17 (`com.samskivert.mustache`): the parser, the standalone-line trimming
//! and the execution of variables and (inverted) sections, with phlox's compiler settings
//! (`escapeHTML (false)`, `defaultValue ("")`, `nullValue ("")`, `emptyStringIsFalse (true)`,
//! `zeroIsFalse (true)`). Partials, blocks, lambdas and delimiter changes are not supported, as
//! phlox rejects them in templates.

/// What a fetcher returns for a name in one context.
pub enum Fetched<D> {
    /// `Template.NO_FETCHER_FOUND`: try the parent context.
    NotFound,
    Null,
    Str(String),
    Bool(bool),
    List(Vec<D>),
    Data(D),
}

/// The `Mustache.Collector` and its `VariableFetcher`.
pub trait Resolver<D: Clone> {
    fn fetch(&self, ctx: &D, name: &str) -> Fetched<D>;
    /// The context of a section whose value is a non-empty string.
    fn string_data(&self, s: String) -> D;
}

#[derive(Clone, Debug)]
struct Text {
    text: Vec<char>,
    lead: isize,
    trail: isize,
    first: bool,
}

impl Text {
    fn new(text: Vec<char>, first: bool) -> Text {
        let lead = blank_pos(&text, true, first);
        let trail = blank_pos(&text, false, first);
        Text { text, lead, trail, first }
    }

    fn leads_blank(&self) -> bool {
        self.lead != -1
    }

    fn trails_blank(&self) -> bool {
        self.trail != -1
    }

    fn trim_lead_blank(&self) -> Text {
        if self.lead == -1 {
            return self.clone();
        }
        let lpos = self.lead + 1;
        let new_trail = if self.trail == -1 { -1 } else { self.trail - lpos };
        Text { text: self.text[lpos as usize..].to_vec(), lead: -1, trail: new_trail, first: self.first }
    }

    fn trim_trail_blank(&self) -> Text {
        if self.trail == -1 {
            return self.clone();
        }
        Text { text: self.text[..self.trail as usize].to_vec(), lead: self.lead, trail: -1, first: self.first }
    }
}

/// `Character.isWhitespace`.
fn is_java_whitespace(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\u{000B}' | '\u{000C}' | '\r' | '\u{001C}'..='\u{001F}')
        || (crate::format::is_space_separator(c) && !matches!(c, '\u{00A0}' | '\u{2007}' | '\u{202F}'))
        || matches!(c, '\u{2028}' | '\u{2029}')
}

fn blank_pos(text: &[char], leading: bool, first: bool) -> isize {
    let len = text.len() as isize;
    if leading {
        for ii in 0..len {
            let c = text[ii as usize];
            if c == '\n' {
                return ii;
            }
            if !is_java_whitespace(c) {
                return -1;
            }
        }
    } else {
        let mut ii = len - 1;
        while ii >= 0 {
            let c = text[ii as usize];
            if c == '\n' {
                return ii + 1;
            }
            if !is_java_whitespace(c) {
                return -1;
            }
            ii -= 1;
        }
    }
    if leading || !first { -1 } else { 0 }
}

#[derive(Clone, Debug)]
struct Section {
    name: String,
    segs: Vec<Seg>,
    inverted: bool,
}

#[derive(Clone, Debug)]
enum Seg {
    Text(Text),
    Var(String),
    Section(Section),
    Faux,
}

/// A compiled template.
#[derive(Clone, Debug)]
pub struct Template {
    segs: Vec<Seg>,
}

#[derive(Debug)]
pub struct ParseError(pub String);

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

struct Acc {
    segs: Vec<Seg>,
    top: bool,
    /// The open tag of a section accumulator: (name, inverted).
    open: Option<(String, bool)>,
}

impl Acc {
    fn add_text(&mut self, text: &mut Vec<char>) {
        if !text.is_empty() {
            let first = self.segs.is_empty() && self.top;
            self.segs.push(Seg::Text(Text::new(std::mem::take(text), first)));
        }
    }
}

impl Template {
    /// `Mustache.compiler ()...compile (source)`.
    pub fn compile(source: &str) -> Result<Template, ParseError> {
        #[derive(PartialEq)]
        enum St {
            Text,
            MatchingStart,
            Tag,
            MatchingEnd,
        }
        let chars: Vec<char> = source.chars().collect();
        let mut stack: Vec<Acc> = vec![Acc { segs: Vec::new(), top: true, open: None }];
        let mut text: Vec<char> = Vec::new();
        let mut state = St::Text;
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            i += 1;
            let mut c = Some(c);
            while let Some(ch) = c.take() {
                match state {
                    St::Text => {
                        if ch == '{' {
                            state = St::MatchingStart;
                        } else {
                            text.push(ch);
                        }
                    }
                    St::MatchingStart => {
                        if ch == '{' {
                            stack.last_mut().unwrap().add_text(&mut text);
                            state = St::Tag;
                        } else {
                            text.push('{');
                            state = St::Text;
                            c = Some(ch);
                        }
                    }
                    St::Tag => {
                        if ch == '}' {
                            state = St::MatchingEnd;
                        } else if ch == '{' && !text.is_empty() && text[0] != '!' {
                            // restoreStartTag
                            let mut t = vec!['{', '{'];
                            t.append(&mut text);
                            text = t;
                            stack.last_mut().unwrap().add_text(&mut text);
                            state = St::MatchingStart;
                        } else {
                            text.push(ch);
                        }
                    }
                    St::MatchingEnd => {
                        if ch == '}' {
                            if !text.is_empty() && text[0] == '=' {
                                return Err(ParseError("Changing the delimiters is not supported".into()));
                            }
                            if !text.is_empty() && text[0] == '{' {
                                if i < chars.len() && chars[i] == '}' {
                                    i += 1;
                                } else {
                                    return Err(ParseError("Invalid triple-mustache tag".into()));
                                }
                                text[0] = '&';
                            }
                            let tag: String = std::mem::take(&mut text).into_iter().collect();
                            add_tag(&mut stack, &tag)?;
                            state = St::Text;
                        } else {
                            text.push('}');
                            state = St::Tag;
                            c = Some(ch);
                        }
                    }
                }
            }
        }
        match state {
            St::Tag => {
                let mut t = vec!['{', '{'];
                t.append(&mut text);
                text = t;
            }
            St::MatchingEnd => {
                let mut t = vec!['{', '{'];
                t.append(&mut text);
                text = t;
                text.push('}');
            }
            St::MatchingStart => text.push('{'),
            St::Text => {}
        }
        stack.last_mut().unwrap().add_text(&mut text);
        if stack.len() > 1 {
            let (name, _) = stack.last().unwrap().open.clone().unwrap();
            return Err(ParseError(format!("Section missing close tag '{name}'")));
        }
        let mut segs = stack.pop().unwrap().segs;
        trim(&mut segs, true);
        Ok(Template { segs })
    }

    /// `execute (context)`.
    pub fn execute<D: Clone, R: Resolver<D>>(&self, root: D, resolver: &R) -> String {
        let mut out = String::new();
        let mut ctx = vec![root];
        execute_segs(&self.segs, &mut ctx, resolver, &mut out);
        out
    }
}

fn add_tag(stack: &mut Vec<Acc>, raw: &str) -> Result<(), ParseError> {
    let tag = raw.trim_matches(|c: char| c <= ' ');
    if tag.is_empty() {
        return Err(ParseError("Invalid tag: empty tag".into()));
    }
    let tag1 = tag[tag.chars().next().unwrap().len_utf8()..].trim_matches(|c: char| c <= ' ').to_string();
    let no_newlines = |t: &str| {
        if t.contains('\n') || t.contains('\r') {
            Err(ParseError(format!("Invalid tag name: contains newline '{t}'")))
        } else {
            Ok(())
        }
    };
    match tag.chars().next().unwrap() {
        '#' | '^' => {
            no_newlines(tag)?;
            let inverted = tag.starts_with('^');
            stack.push(Acc { segs: Vec::new(), top: false, open: Some((tag1, inverted)) });
        }
        '/' => {
            no_newlines(tag)?;
            if stack.len() == 1 {
                return Err(ParseError(format!("Section close tag with no open tag '{tag1}'")));
            }
            let acc = stack.pop().unwrap();
            let (name, inverted) = acc.open.unwrap();
            if name != tag1 {
                return Err(ParseError(format!("Section close tag with mismatched open tag '{tag1}' != '{name}'")));
            }
            let mut segs = acc.segs;
            trim(&mut segs, false);
            stack.last_mut().unwrap().segs.push(Seg::Section(Section { name: tag1, segs, inverted }));
        }
        '!' => stack.last_mut().unwrap().segs.push(Seg::Faux),
        '&' => {
            no_newlines(tag)?;
            stack.last_mut().unwrap().segs.push(Seg::Var(tag1));
        }
        '>' | '<' | '$' => return Err(ParseError(format!("Unsupported tag '{tag}'"))),
        _ => {
            no_newlines(tag)?;
            stack.last_mut().unwrap().segs.push(Seg::Var(tag.to_string()));
        }
    }
    Ok(())
}

fn first_leads_blank(s: &Section) -> bool {
    matches!(s.segs.first(), Some(Seg::Text(t)) if t.leads_blank())
}

fn last_trails_blank(s: &Section) -> bool {
    matches!(s.segs.last(), Some(Seg::Text(t)) if t.trails_blank())
}

/// `Mustache.trim`: drops the line of a section tag that stands alone on it.
fn trim(segs: &mut [Seg], top: bool) {
    let ll = segs.len();
    for ii in 0..ll {
        let prev_blank = (ii == 0 && top) || (ii > 0 && matches!(&segs[ii - 1], Seg::Text(t) if t.trails_blank()));
        let next_blank =
            (ii + 1 == ll && top) || (ii + 1 < ll && matches!(&segs[ii + 1], Seg::Text(t) if t.leads_blank()));
        match &segs[ii] {
            Seg::Section(sect) => {
                let first_lead = first_leads_blank(sect);
                if prev_blank && first_lead {
                    if ii > 0
                        && let Seg::Text(t) = &segs[ii - 1]
                    {
                        segs[ii - 1] = Seg::Text(t.trim_trail_blank());
                    }
                    if let Seg::Section(sect) = &mut segs[ii]
                        && let Some(Seg::Text(t)) = sect.segs.first()
                    {
                        sect.segs[0] = Seg::Text(t.trim_lead_blank());
                    }
                }
                let last_trail = match &segs[ii] {
                    Seg::Section(s) => last_trails_blank(s),
                    _ => false,
                };
                if next_blank && last_trail {
                    if let Seg::Section(sect) = &mut segs[ii] {
                        let idx = sect.segs.len() - 1;
                        if let Seg::Text(t) = &sect.segs[idx] {
                            sect.segs[idx] = Seg::Text(t.trim_trail_blank());
                        }
                    }
                    if ii + 1 < ll
                        && let Seg::Text(t) = &segs[ii + 1]
                    {
                        segs[ii + 1] = Seg::Text(t.trim_lead_blank());
                    }
                }
            }
            Seg::Faux => {
                if prev_blank && next_blank {
                    if ii > 0
                        && let Seg::Text(t) = &segs[ii - 1]
                    {
                        segs[ii - 1] = Seg::Text(t.trim_trail_blank());
                    }
                    if ii + 1 < ll
                        && let Seg::Text(t) = &segs[ii + 1]
                    {
                        segs[ii + 1] = Seg::Text(t.trim_lead_blank());
                    }
                }
            }
            _ => {}
        }
    }
}

/// `getValue` for names other than `-first`, `-last` and `-index`: the innermost context with a
/// fetcher for the name.
fn get_value<D: Clone, R: Resolver<D>>(ctx: &[D], name: &str, resolver: &R) -> Fetched<D> {
    for d in ctx.iter().rev() {
        match resolver.fetch(d, name) {
            Fetched::NotFound => continue,
            v => return v,
        }
    }
    Fetched::NotFound
}

fn execute_segs<D: Clone, R: Resolver<D>>(segs: &[Seg], ctx: &mut Vec<D>, resolver: &R, out: &mut String) {
    for seg in segs {
        match seg {
            Seg::Text(t) => out.extend(t.text.iter()),
            Seg::Faux => {}
            Seg::Var(name) => match get_value(ctx, name, resolver) {
                Fetched::NotFound | Fetched::Null => {}
                Fetched::Str(s) => out.push_str(&s),
                Fetched::Bool(b) => out.push_str(if b { "true" } else { "false" }),
                Fetched::List(_) | Fetched::Data(_) => {}
            },
            Seg::Section(sect) => {
                let value = get_value(ctx, &sect.name, resolver);
                if sect.inverted {
                    let run = match value {
                        Fetched::NotFound | Fetched::Null => true,
                        Fetched::List(l) => l.is_empty(),
                        Fetched::Bool(b) => !b,
                        Fetched::Str(s) => s.is_empty(),
                        Fetched::Data(_) => false,
                    };
                    if run {
                        execute_segs(&sect.segs, ctx, resolver, out);
                    }
                } else {
                    match value {
                        Fetched::NotFound | Fetched::Null => {}
                        Fetched::List(items) => {
                            for item in items {
                                ctx.push(item);
                                execute_segs(&sect.segs, ctx, resolver, out);
                                ctx.pop();
                            }
                        }
                        Fetched::Bool(b) => {
                            if b {
                                execute_segs(&sect.segs, ctx, resolver, out);
                            }
                        }
                        Fetched::Str(s) => {
                            if !s.is_empty() {
                                ctx.push(resolver.string_data(s));
                                execute_segs(&sect.segs, ctx, resolver, out);
                                ctx.pop();
                            }
                        }
                        Fetched::Data(d) => {
                            ctx.push(d);
                            execute_segs(&sect.segs, ctx, resolver, out);
                            ctx.pop();
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct R;
    impl Resolver<String> for R {
        fn fetch(&self, _ctx: &String, name: &str) -> Fetched<String> {
            match name {
                "yes" => Fetched::Bool(true),
                "no" => Fetched::Bool(false),
                "x" => Fetched::Str("X".into()),
                _ => Fetched::Null,
            }
        }
        fn string_data(&self, s: String) -> String {
            s
        }
    }

    fn run(t: &str) -> String {
        Template::compile(t).unwrap().execute(String::new(), &R)
    }

    #[test]
    fn standalone_lines() {
        assert_eq!(run("a\n{{#yes}}\nb\n{{/yes}}\nc\n"), "a\nb\nc\n");
        assert_eq!(run("a\n{{#no}}\nb\n{{/no}}\nc\n"), "a\nc\n");
        assert_eq!(run("{{#yes}}{{x}}{{/yes}}\n"), "X\n");
        assert_eq!(run("a {{^no}}b{{/no}} c"), "a b c");
    }
}
