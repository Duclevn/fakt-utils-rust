//! Colours for XML, one display row at a time. It never fails: text that is not XML gets some colour.

/// What a piece of a row is; a user interface gives each its colour.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Text,
    /// `<`, `</`, `>`, `/>` and `=`.
    Punctuation,
    Tag,
    Attribute,
    Value,
    Comment,
    /// The XML declaration, other processing instructions and the document type.
    Meta,
    Cdata,
}

/// Where the row before ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum State {
    #[default]
    Text,
    /// In a tag's name; `true` when nothing of the name has been read yet.
    Name(bool),
    /// In a tag, after its name.
    Tag,
    /// In an attribute value, ended by this quote.
    Value(u8),
    Comment,
    Cdata,
    Instruction,
    /// In a document type; `true` inside its `[ ]`.
    Doctype(bool),
}

/// The marks a row break must not cut in two, or neither row would see them.
const TOKENS: [&[u8]; 9] = [b"<!--", b"-->", b"<![CDATA[", b"]]>", b"<!DOCTYPE", b"<?", b"?>", b"</", b"/>"];

/// Whether cutting `text` at `at` would cut one of the marks above.
pub fn cuts_token(text: &[u8], at: usize) -> bool {
    TOKENS.iter().any(|t| (1..t.len()).any(|k| at >= k && text[at - k..].starts_with(t)))
}

/// Reads one row from `state`, tells `emit` each piece in order, and returns the state the next row starts in.
pub fn lex(mut state: State, row: &str, mut emit: impl FnMut(Kind, usize, usize)) -> State {
    let b = row.as_bytes();
    let mut i = 0;
    // The end of `mark`, or of the row when it is not in it.
    let until = |from: usize, mark: &str| row[from..].find(mark).map(|k| from + k + mark.len());
    while i < b.len() {
        let start = i;
        match state {
            State::Text => {
                if b[i] != b'<' {
                    i = row[i..].find('<').map_or(b.len(), |k| i + k);
                    emit(Kind::Text, start, i);
                } else if row[i..].starts_with("<!--") {
                    // Not yet `-->`: the mark's own dashes do not end it.
                    emit(Kind::Comment, start, start + 4);
                    (i, state) = (start + 4, State::Comment);
                } else if row[i..].starts_with("<![CDATA[") {
                    emit(Kind::Cdata, start, start + 9);
                    (i, state) = (start + 9, State::Cdata);
                } else if row[i..].starts_with("<?") {
                    emit(Kind::Meta, start, start + 2);
                    (i, state) = (start + 2, State::Instruction);
                } else if row[i..].starts_with("<!") {
                    emit(Kind::Meta, start, start + 2);
                    (i, state) = (start + 2, State::Doctype(false));
                } else {
                    i += if row[i..].starts_with("</") { 2 } else { 1 };
                    emit(Kind::Punctuation, start, i);
                    state = State::Name(true);
                }
            }
            State::Name(first) => {
                i = b[i..].iter().position(|c| c.is_ascii_whitespace() || b"<>/=\"'".contains(c)).map_or(b.len(), |k| i + k);
                if i > start {
                    emit(Kind::Tag, start, i);
                }
                state = if i == b.len() { State::Name(first && i == start) } else { State::Tag };
            }
            State::Tag => match b[i] {
                b'>' => {
                    i += 1;
                    emit(Kind::Punctuation, start, i);
                    state = State::Text;
                }
                b'/' if b.get(i + 1) == Some(&b'>') => {
                    i += 2;
                    emit(Kind::Punctuation, start, i);
                    state = State::Text;
                }
                // The tag was never closed: the next one starts.
                b'<' => state = State::Text,
                b'=' | b'/' => {
                    i += 1;
                    emit(Kind::Punctuation, start, i);
                }
                q @ (b'"' | b'\'') => {
                    i += 1;
                    emit(Kind::Value, start, i);
                    state = State::Value(q);
                }
                c if c.is_ascii_whitespace() => {
                    i = b[i..].iter().position(|c| !c.is_ascii_whitespace()).map_or(b.len(), |k| i + k);
                    emit(Kind::Text, start, i);
                }
                _ => {
                    i = b[i..].iter().position(|c| c.is_ascii_whitespace() || b"<>/=\"'".contains(c)).map_or(b.len(), |k| i + k);
                    emit(Kind::Attribute, start, i);
                }
            },
            State::Value(q) => {
                i = b[i..].iter().position(|c| *c == q || *c == b'<').map_or(b.len(), |k| i + k);
                match b.get(i) {
                    Some(b'<') => state = State::Text,
                    Some(_) => (i, state) = (i + 1, State::Tag),
                    None => {}
                }
                if i > start {
                    emit(Kind::Value, start, i);
                }
            }
            State::Comment | State::Cdata | State::Instruction => {
                let (mark, kind) = match state {
                    State::Comment => ("-->", Kind::Comment),
                    State::Cdata => ("]]>", Kind::Cdata),
                    _ => ("?>", Kind::Meta),
                };
                match until(i, mark) {
                    Some(end) => (i, state) = (end, State::Text),
                    None => i = b.len(),
                }
                emit(kind, start, i);
            }
            State::Doctype(inside) => {
                let end = b[i..].iter().position(|c| if inside { *c == b']' } else { matches!(c, b'[' | b'>') });
                match end {
                    Some(k) => {
                        i += k + 1;
                        state = match b[i - 1] {
                            b'>' => State::Text,
                            c => State::Doctype(c == b'['),
                        };
                    }
                    None => i = b.len(),
                }
                emit(Kind::Meta, start, i);
            }
        }
    }
    // A line break ends a name; a row break inside a line does not, and the buffer tells the two apart.
    state
}

/// What a line break does to the state at the end of its line.
pub fn line_break(state: State) -> State {
    match state {
        State::Name(false) => State::Tag,
        other => other,
    }
}

/// How many elements a row leaves open, and how many begun before it that it ends: `(opened, ended)`.
pub fn balance(state: State, row: &str) -> (usize, usize) {
    let (mut opened, mut ended) = (0, 0);
    lex(state, row, |kind, a, z| {
        if kind == Kind::Punctuation {
            match &row[a..z] {
                "<" => opened += 1,
                "</" | "/>" if opened > 0 => opened -= 1,
                "</" | "/>" => ended += 1,
                _ => {}
            }
        }
    });
    (opened, ended)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pieces(row: &str) -> Vec<(Kind, String)> {
        let mut out = vec![];
        let mut at = 0;
        lex(State::Text, row, |k, a, z| {
            assert_eq!(a, at, "a gap in {row:?}");
            at = z;
            out.push((k, row[a..z].to_string()));
        });
        assert_eq!(at, row.len());
        out
    }

    #[test]
    fn a_tag_has_its_parts() {
        let p = pieces("<cbc:ID schemeID=\"0088\">é</cbc:ID>");
        let want = [
            (Kind::Punctuation, "<"),
            (Kind::Tag, "cbc:ID"),
            (Kind::Text, " "),
            (Kind::Attribute, "schemeID"),
            (Kind::Punctuation, "="),
            (Kind::Value, "\""),
            (Kind::Value, "0088\""),
            (Kind::Punctuation, ">"),
            (Kind::Text, "é"),
            (Kind::Punctuation, "</"),
            (Kind::Tag, "cbc:ID"),
            (Kind::Punctuation, ">"),
        ];
        assert_eq!(p, want.map(|(k, s)| (k, s.to_string())));
    }

    #[test]
    fn comments_cdata_and_declarations_go_over_rows() {
        let end = |state, row| lex(state, row, |_, _, _| {});
        assert_eq!(end(State::Text, "<!-- a"), State::Comment);
        assert_eq!(end(State::Comment, "b --> <a"), State::Name(false));
        assert_eq!(end(State::Text, "<![CDATA[ <a>"), State::Cdata);
        assert_eq!(end(State::Cdata, "]]>"), State::Text);
        assert_eq!(end(State::Text, "<!DOCTYPE a [ <!ENTITY b '>'>"), State::Doctype(true));
        assert_eq!(end(State::Doctype(true), "]>"), State::Text);
        assert_eq!(end(State::Text, "<a b='"), State::Value(b'\''));
        // `<!-->` does not end itself.
        assert_eq!(end(State::Text, "<!-->"), State::Comment);
    }

    #[test]
    fn balance_counts_what_a_row_opens_and_ends() {
        assert_eq!(balance(State::Text, "<a><b>1</b>"), (1, 0));
        assert_eq!(balance(State::Text, "</a></b><c>"), (1, 2));
        assert_eq!(balance(State::Text, "<a x='>'/><b/>"), (0, 0));
        assert_eq!(balance(State::Tag, "x='1'/>"), (0, 1));
        assert_eq!(balance(State::Text, "<?xml?><!-- <a> --><a>"), (1, 0));
    }

    #[test]
    fn broken_xml_never_fails_or_leaves_a_gap() {
        for row in ["<", "</", "<a", "<a <b>", "<a b=\"<c>", "a > b", "<!", "<!-", "<![CDATA", "= \" '", "é<é é='é'>é", "< a>", "<>", "&amp;"] {
            pieces(row);
        }
    }
}
