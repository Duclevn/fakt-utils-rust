//! Whether an expression is XPath 1.0, as the JDK's `XPath.compile` sees it: the syntax, and the
//! functions with how many arguments they take. Prefixes need no declaration.

#[derive(Clone, PartialEq)]
enum Token {
    /// With its prefix, if any.
    Name(String),
    /// `*` and `a:*` where a name is awaited.
    Any,
    Value,
    Variable,
    Sign(&'static str),
}

const SIGNS: [&str; 20] = ["::", "//", "..", "!=", "<=", ">=", "/", ".", "@", "(", ")", "[", "]", ",", "|", "+", "-", "=", "<", ">"];
const AXES: [&str; 13] = [
    "ancestor",
    "ancestor-or-self",
    "attribute",
    "child",
    "descendant",
    "descendant-or-self",
    "following",
    "following-sibling",
    "namespace",
    "parent",
    "preceding",
    "preceding-sibling",
    "self",
];

/// The fewest and the most arguments.
fn arguments(function: &str) -> Option<(usize, usize)> {
    Some(match function {
        "last" | "position" | "true" | "false" | "current" => (0, 0),
        "local-name" | "namespace-uri" | "name" | "string" | "string-length" | "normalize-space" | "number" | "generate-id" => (0, 1),
        "count"
        | "id"
        | "boolean"
        | "not"
        | "lang"
        | "sum"
        | "floor"
        | "ceiling"
        | "round"
        | "function-available"
        | "element-available"
        | "system-property"
        | "unparsed-entity-uri" => (1, 1),
        "starts-with" | "contains" | "substring-before" | "substring-after" => (2, 2),
        "substring" => (2, 3),
        "translate" => (3, 3),
        "concat" => (2, usize::MAX),
        _ => return None,
    })
}

fn name_length(text: &str) -> usize {
    let is_start = |c: char| c.is_alphabetic() || c == '_';
    if !text.starts_with(is_start) {
        return 0;
    }
    text.find(|c: char| !(is_start(c) || c.is_numeric() || matches!(c, '-' | '.' | '\u{B7}'))).unwrap_or(text.len())
}

fn tokens(text: &str) -> Option<Vec<Token>> {
    let mut out: Vec<Token> = Vec::new();
    let mut rest = text;
    loop {
        rest = rest.trim_start_matches([' ', '\t', '\r', '\n']);
        let first = match rest.chars().next() {
            Some(c) => c,
            None => return Some(out),
        };
        let (token, length) = if first == '"' || first == '\'' {
            (Token::Value, rest[1..].find(first)? + 2)
        } else if first.is_ascii_digit() || (first == '.' && rest[1..].starts_with(|c: char| c.is_ascii_digit())) {
            let whole = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
            let part = rest[whole..].strip_prefix('.').map_or(0, |r| 1 + r.find(|c: char| !c.is_ascii_digit()).unwrap_or(r.len()));
            (Token::Value, whole + part)
        } else if first == '*' {
            // It multiplies after an operand.
            let after = matches!(
                out.last(),
                None | Some(Token::Sign("::" | "//" | "/" | "@" | "(" | "[" | "," | "|" | "+" | "-" | "=" | "!=" | "<" | "<=" | ">" | ">=" | "*" | "op"))
            );
            (if after { Token::Any } else { Token::Sign("*") }, 1)
        } else if first == '$' {
            let (name, length) = qualified(&rest[1..])?;
            if name == Token::Any {
                return None;
            }
            (Token::Variable, length + 1)
        } else if name_length(rest) > 0 {
            let (token, length) = qualified(rest)?;
            let after = matches!(out.last(), Some(Token::Name(_) | Token::Any | Token::Value | Token::Variable | Token::Sign(")" | "]" | "." | "..")));
            match &token {
                Token::Name(n) if after && matches!(n.as_str(), "and" | "or" | "div" | "mod") => (Token::Sign("op"), length),
                _ => (token, length),
            }
        } else {
            let sign = SIGNS.iter().find(|s| rest.starts_with(**s))?;
            (Token::Sign(sign), sign.len())
        };
        out.push(token);
        rest = &rest[length..];
    }
}

fn qualified(text: &str) -> Option<(Token, usize)> {
    let prefix = name_length(text);
    if prefix == 0 {
        return None;
    }
    if let Some(local) = text[prefix..].strip_prefix(':').filter(|l| !l.starts_with(':')) {
        if local.starts_with('*') {
            return Some((Token::Any, prefix + 2));
        }
        let length = name_length(local);
        return (length > 0).then(|| (Token::Name(text[..prefix + 1 + length].into()), prefix + 1 + length));
    }
    Some((Token::Name(text[..prefix].into()), prefix))
}

struct Parser {
    tokens: Vec<Token>,
    at: usize,
    depth: usize,
}

impl Parser {
    fn is(&self, ahead: usize, sign: &str) -> bool {
        matches!(self.tokens.get(self.at + ahead), Some(Token::Sign(s)) if *s == sign)
    }

    fn take(&mut self, sign: &str) -> bool {
        let is = self.is(0, sign);
        self.at += usize::from(is);
        is
    }

    /// The operators bind differently, which makes no difference to what is allowed. A minus stands
    /// before an operand of `*` too, but not twice.
    fn expression(&mut self) -> bool {
        self.depth += 1;
        if self.depth > 200 {
            return false;
        }
        loop {
            self.take("-");
            let (mut is_union, mut only_nodes) = (false, true);
            loop {
                let start = self.at;
                if !self.path() {
                    return false;
                }
                only_nodes &= self.is_nodes(start);
                if !self.take("|") {
                    break;
                }
                is_union = true;
            }
            if is_union && !only_nodes {
                return false;
            }
            if !["op", "*", "+", "-", "=", "!=", "<", "<=", ">", ">="].iter().any(|s| self.take(s)) {
                self.depth -= 1;
                return true;
            }
        }
    }

    /// Whether the path from `start` gives nodes, as each in a union has to. Java takes some of
    /// the others too, depending on what is next to them.
    fn is_nodes(&self, start: usize) -> bool {
        let ends_as_path = || {
            let mut depth = 0;
            self.tokens[start..self.at].iter().any(|t| {
                match t {
                    Token::Sign("(" | "[") => depth += 1,
                    Token::Sign(")" | "]") => depth -= 1,
                    _ => {}
                }
                depth == 0 && matches!(t, Token::Sign("/" | "//"))
            })
        };
        match &self.tokens[start] {
            Token::Value => false,
            Token::Variable | Token::Sign("(") => ends_as_path(),
            Token::Name(n) if matches!(self.tokens.get(start + 1), Some(Token::Sign("("))) => {
                is_node_type(n) || matches!(n.as_str(), "id" | "current") || ends_as_path()
            }
            _ => true,
        }
    }

    fn path(&mut self) -> bool {
        let is_filter = match self.tokens.get(self.at) {
            Some(Token::Value) => {
                self.at += 1;
                return !["/", "//", "["].iter().any(|s| self.is(0, s));
            }
            Some(Token::Variable) => {
                self.at += 1;
                true
            }
            Some(Token::Sign("(")) => {
                self.at += 1;
                if !self.expression() || !self.take(")") {
                    return false;
                }
                true
            }
            Some(Token::Name(n)) if self.is(1, "(") && !is_node_type(n) => {
                let name = n.clone();
                self.at += 2;
                if !self.call(&name) {
                    return false;
                }
                true
            }
            _ => false,
        };
        if is_filter {
            if !self.predicates() {
                return false;
            }
            if !self.take("/") && !self.take("//") {
                return true;
            }
        } else if self.take("/") {
            if !matches!(self.tokens.get(self.at), Some(Token::Name(_) | Token::Any | Token::Sign("." | ".." | "@"))) {
                return true;
            }
        } else {
            self.take("//");
        }
        loop {
            if !self.step() {
                return false;
            }
            if !self.take("/") && !self.take("//") {
                return true;
            }
        }
    }

    fn call(&mut self, name: &str) -> bool {
        let mut count = 0;
        if !self.take(")") {
            loop {
                if !self.expression() {
                    return false;
                }
                count += 1;
                if !self.take(",") {
                    break;
                }
            }
            if !self.take(")") {
                return false;
            }
        }
        name.contains(':') || arguments(name).is_some_and(|(least, most)| (least..=most).contains(&count))
    }

    fn step(&mut self) -> bool {
        if self.take(".") || self.take("..") {
            return !self.is(0, "[");
        }
        if !self.take("@") && self.is(1, "::") {
            let Some(Token::Name(axis)) = self.tokens.get(self.at) else { return false };
            if !AXES.contains(&axis.as_str()) {
                return false;
            }
            self.at += 2;
        }
        match self.tokens.get(self.at) {
            Some(Token::Any) => self.at += 1,
            Some(Token::Name(n)) => {
                let takes_name = n == "processing-instruction";
                let is_type = is_node_type(n);
                self.at += 1;
                if self.take("(") {
                    if !is_type {
                        return false;
                    }
                    if takes_name && self.tokens.get(self.at) == Some(&Token::Value) {
                        self.at += 1;
                    }
                    if !self.take(")") {
                        return false;
                    }
                }
            }
            _ => return false,
        }
        self.predicates()
    }

    fn predicates(&mut self) -> bool {
        while self.take("[") {
            if !self.expression() || !self.take("]") {
                return false;
            }
        }
        true
    }
}

fn is_node_type(name: &str) -> bool {
    matches!(name, "text" | "node" | "comment" | "processing-instruction")
}

pub fn is_valid(text: &str) -> bool {
    let Some(tokens) = tokens(text) else { return false };
    let mut parser = Parser { tokens, at: 0, depth: 0 };
    parser.expression() && parser.at == parser.tokens.len()
}

#[cfg(test)]
mod tests {
    /// Java's answers. It also takes some that are no XPath, by the way it reads names.
    #[test]
    fn agrees_with_java() {
        let (mut only_java, mut only_here) = (Vec::new(), Vec::new());
        for line in include_str!("../tests/xpath.tsv").lines() {
            let (java, text) = line.split_once('\t').unwrap();
            let is_valid = super::is_valid(&text.replace("\\n", "\n"));
            match (java == "1", is_valid) {
                (true, false) => only_java.push(text),
                (false, true) => only_here.push(text),
                _ => {}
            }
        }
        assert_eq!(
            (only_java, only_here),
            (vec!["a:b:c", "a: b", "a\u{a0}b", "@ or#", "::text() ", "::text('x')", "$a:ba:b", "$a:b1# ", "::position() * $a:b"], Vec::new())
        );
    }
}
