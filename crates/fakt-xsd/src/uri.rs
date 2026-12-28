//! `xs:anyURI` as the JDK's validator reads it: what remains of a URI after it has escaped the characters that
//! are not allowed there (`AnyURIDV`), by the rules of its class `URI`.

/// Letters, digits and the marks: what can be anywhere.
fn is_unreserved(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b)
}

fn is_path(b: u8) -> bool {
    is_unreserved(b) || b";/:@&=+$,".contains(&b)
}

fn is_any(b: u8) -> bool {
    is_path(b) || b"?[]".contains(&b)
}

/// What the validator writes as %XX before it looks: these are never an error.
fn is_escaped(b: u8) -> bool {
    !(0x21..0x7F).contains(&b) || b"<>\"{}|\\^~`".contains(&b)
}

/// Whether all of `text` is allowed, with escapes that are complete.
fn all(text: &str, allowed: fn(u8) -> bool) -> bool {
    let text = text.as_bytes();
    text.iter().enumerate().all(|(i, &b)| match b {
        b'%' => text.get(i + 1..i + 3).is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit)),
        _ => allowed(b) || is_escaped(b),
    })
}

pub fn is_uri(text: &str) -> bool {
    let mut rest = text;
    let mut has_scheme = false;
    if let Some(colon) = text.find(':')
        && !text[..colon].contains(['/', '?', '#'])
    {
        let scheme = &text[..colon];
        if !scheme.starts_with(|c: char| c.is_ascii_alphabetic()) || !scheme.bytes().all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b)) {
            return false;
        }
        rest = &text[colon + 1..];
        has_scheme = true;
        if rest.is_empty() || rest.starts_with('#') {
            return false;
        }
    }
    if let Some(after) = rest.strip_prefix("//") {
        let (authority, path) = after.split_at(after.find(['/', '?', '#']).unwrap_or(after.len()));
        if after.is_empty() {
            return false;
        }
        // The brackets of an IPv6 address are the only thing here that a path could not have.
        if is_ipv6_authority(authority) {
            rest = path;
        }
    }
    let (rest, fragment) = rest.split_once('#').unwrap_or((rest, ""));
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let allowed = if has_scheme && !path.starts_with('/') { is_any } else { is_path };
    all(path, allowed) && all(query, is_any) && all(fragment, is_any)
}

/// `[address]`, with or without a user before it and a port after it.
fn is_ipv6_authority(authority: &str) -> bool {
    let (user, server) = authority.split_once('@').map_or(("", authority), |(user, server)| (user, server));
    let Some((address, port)) = server.strip_prefix('[').and_then(|s| s.split_once(']')) else { return false };
    let port_is_valid = match port.strip_prefix(':') {
        // Java's parseInt, which takes a plus sign.
        Some(number) => number.is_empty() || number.parse::<i32>().is_ok_and(|n| (0..=65535).contains(&n)),
        None => port.is_empty(),
    };
    port_is_valid && all(user, |b| is_unreserved(b) || b";:&=+$,".contains(&b)) && is_ipv6(address)
}

fn is_ipv6(address: &str) -> bool {
    // At most one "::", which stands for at least one group.
    let (before, after) = address.split_once("::").map_or((address, None), |(a, b)| (a, Some(b)));
    let groups = |part: &str, last: bool| -> Option<usize> {
        if part.is_empty() {
            return Some(0);
        }
        let list: Vec<&str> = part.split(':').collect();
        list.iter().enumerate().try_fold(0, |count, (i, group)| {
            if (1..=4).contains(&group.len()) && group.bytes().all(|b| b.is_ascii_hexdigit()) {
                Some(count + 1)
            } else {
                (last && i + 1 == list.len() && is_ipv4(group)).then_some(count + 2)
            }
        })
    };
    match after {
        None => groups(before, true) == Some(8),
        Some(after) => groups(before, false).zip(groups(after, true)).is_some_and(|(a, b)| a + b <= 7),
    }
}

fn is_ipv4(address: &str) -> bool {
    address.split('.').count() == 4
        && address.split('.').all(|n| (1..=3).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()) && n.parse::<u16>().is_ok_and(|n| n <= 255))
}
