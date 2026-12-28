//! The Peppol SML lookup: the DNS name of a participant (`PeppolNaptrURLProvider`), a NAPTR
//! query (`NaptrLookup` of ph-dns over dnsjava) and the U-NAPTR resolution (`NaptrResolver`).

use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, UdpSocket};
use std::time::Duration;

use crate::id::Identifier;

/// `PeppolNaptrURLProvider.DNS_UNAPTR_SERVICE_NAME_META_SMP`.
pub const SERVICE_META_SMP: &str = "Meta:SMP";

/// `ESML.PEPPOL_PRODUCTION.getDNSZone ()` and `ESML.PEPPOL_TEST.getDNSZone ()`.
pub const ZONE_PRODUCTION: &str = "participant.sml.prod.tech.peppol.org.";
pub const ZONE_TEST: &str = "participant.sml.test.tech.peppol.org.";

/// `ENaptrLookupStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LookupStatus {
    Successful,
    Unrecoverable,
    TryAgain,
    HostNotFound,
    TypeNotFound,
    DnssecValidationFailed,
}

impl LookupStatus {
    pub fn is_success(self) -> bool {
        self == LookupStatus::Successful
    }

    pub fn is_technical_failure(self) -> bool {
        matches!(self, LookupStatus::TryAgain | LookupStatus::Unrecoverable | LookupStatus::DnssecValidationFailed)
    }

    pub fn name(self) -> &'static str {
        match self {
            LookupStatus::Successful => "SUCCESSFUL",
            LookupStatus::Unrecoverable => "UNRECOVERABLE",
            LookupStatus::TryAgain => "TRY_AGAIN",
            LookupStatus::HostNotFound => "HOST_NOT_FOUND",
            LookupStatus::TypeNotFound => "TYPE_NOT_FOUND",
            LookupStatus::DnssecValidationFailed => "DNSSEC_VALIDATION_FAILED",
        }
    }
}

/// `ELookupNetworkMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkMode {
    UdpTcp,
    Udp,
    Tcp,
}

/// One NAPTR record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NaptrRecord {
    pub order: u16,
    pub preference: u16,
    pub flags: String,
    pub service: String,
    pub regexp: String,
    pub replacement: String,
}

/// `NaptrLookupResult`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LookupResult {
    pub status: LookupStatus,
    pub records: Vec<NaptrRecord>,
    pub error_message: String,
}

impl LookupResult {
    pub fn success(records: Vec<NaptrRecord>) -> LookupResult {
        LookupResult { status: LookupStatus::Successful, records, error_message: String::new() }
    }

    pub fn failure(status: LookupStatus, message: &str) -> LookupResult {
        LookupResult { status, records: Vec::new(), error_message: message.into() }
    }
}

/// `SMPDNSResolutionException.EErrorCode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolutionError {
    DomainNameSyntaxError,
    DnssecValidationFailed,
    DnsTechnicalFailure,
    ParticipantNotRegistered,
    NoMatchingSmpService,
    ResolvedUriSyntaxError,
}

impl ResolutionError {
    /// `isParticipantUnknown`.
    pub fn is_participant_unknown(self) -> bool {
        self == ResolutionError::ParticipantNotRegistered
    }
}

/// An `SMPDNSResolutionException`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    pub code: ResolutionError,
    pub message: String,
}

/// `AbstractBDXLURLProvider.getHashValueStringRepresentation`: Base32 of SHA-256, no padding,
/// lower case.
pub fn hash_value(value: &str) -> String {
    let digest = ring::digest::digest(&ring::digest::SHA256, value.as_bytes());
    const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    let mut out = String::new();
    let mut acc: u64 = 0;
    let mut bits = 0;
    for &b in digest.as_ref() {
        acc = (acc << 8) | b as u64;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(ALPHABET[((acc >> bits) & 31) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(ALPHABET[((acc << (5 - bits)) & 31) as usize] as char);
    }
    out
}

/// `PeppolNaptrURLProvider.getDNSNameOfParticipant`: lower-cased value hashed, then the scheme,
/// then the zone, without a final dot.
pub fn dns_name_of_participant(participant: &Identifier, zone: &str) -> String {
    let mut ret = String::new();
    ret.push_str(&hash_value(&participant.value.to_lowercase()));
    ret.push('.');
    if !participant.scheme.is_empty() {
        ret.push_str(&participant.scheme.to_lowercase());
        ret.push('.');
    }
    ret.push_str(zone);
    if ret.ends_with('.') {
        ret.pop();
    }
    ret
}

/// `NaptrResolver.getAppliedNAPTRRegEx`: `!regex!replacement!flags` applied to the domain name.
pub fn applied_regex(naptr_regex: &str, domain_name: &str) -> Option<String> {
    let sep = naptr_regex.chars().next()?;
    let body = &naptr_regex[sep.len_utf8()..];
    let second = body.find(sep)?;
    let mut regex = body[..second].to_string();
    if !regex.starts_with('^') {
        regex.insert(0, '^');
    }
    if !regex.ends_with('$') {
        regex.push('$');
    }
    let rest = &body[second + sep.len_utf8()..];
    let third = rest.find(sep)?;
    let replacement = &rest[..third];
    let flags = &rest[third + sep.len_utf8()..];
    let pattern = regex::RegexBuilder::new(&regex).case_insensitive(flags.eq_ignore_ascii_case("i")).build().ok()?;
    // Java's Matcher.replaceAll: `$n` and `\x` in the replacement.
    let mut result = String::new();
    let mut last = 0;
    for caps in pattern.captures_iter(domain_name) {
        let whole = caps.get(0)?;
        result.push_str(&domain_name[last..whole.start()]);
        let mut chars = replacement.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '\\' => result.push(chars.next()?),
                // `${name}`, or the longest number that is a group; one that is none makes the whole rule void.
                '$' if chars.peek() == Some(&'{') => {
                    chars.next();
                    let name: String = chars.by_ref().take_while(|c| *c != '}').collect();
                    pattern.capture_names().flatten().find(|n| *n == name)?;
                    result.push_str(caps.name(&name).map_or("", |m| m.as_str()));
                }
                '$' => {
                    let mut index = chars.next()?.to_digit(10)? as usize;
                    if index >= caps.len() {
                        return None;
                    }
                    while let Some(d) = chars.peek().and_then(|d| d.to_digit(10)) {
                        let longer = index * 10 + d as usize;
                        if longer >= caps.len() {
                            break;
                        }
                        index = longer;
                        chars.next();
                    }
                    result.push_str(caps.get(index).map_or("", |m| m.as_str()));
                }
                _ => result.push(c),
            }
        }
        last = whole.end();
    }
    result.push_str(&domain_name[last..]);
    Some(result)
}

/// `NaptrResolver.resolveUNAPTR` with flags `U`.
pub fn resolve_u_naptr(domain_name: &str, records: &[NaptrRecord], service_name: &str) -> Option<String> {
    let mut matching: Vec<&NaptrRecord> =
        records.iter().filter(|r| r.flags.eq_ignore_ascii_case("U") && r.service.eq_ignore_ascii_case(service_name)).collect();
    matching.sort_by(|a, b| a.order.cmp(&b.order).then(a.preference.cmp(&b.preference)));
    for record in matching {
        if record.regexp.encode_utf16().count() > 3 {
            if let Some(result) = applied_regex(&record.regexp, domain_name) {
                return Some(result);
            }
        }
    }
    None
}

/// One NAPTR query of a domain name in a network mode.
pub trait NaptrQuery: Send + Sync {
    fn run(&self, domain_name: &str, mode: NetworkMode) -> LookupResult;
}

/// `TcpFirstNaptrUrlProvider.getSMPURIOfParticipant`: TCP first, then the library's UDP-then-TCP
/// only after a technical failure.
pub fn smp_uri_of_participant(participant: &Identifier, zone: &str, query: &dyn NaptrQuery) -> Result<String, Resolution> {
    let dns_name = dns_name_of_participant(participant, zone);
    if !valid_dns_name(&dns_name) {
        return Err(Resolution { code: ResolutionError::DomainNameSyntaxError, message: format!("Failed to parse DNS name '{dns_name}'") });
    }
    let mut result = query.run(&dns_name, NetworkMode::Tcp);
    if result.status.is_technical_failure() {
        result = query.run(&dns_name, NetworkMode::UdpTcp);
    }
    if result.status == LookupStatus::DnssecValidationFailed {
        return Err(Resolution {
            code: ResolutionError::DnssecValidationFailed,
            message: format!("DNSSEC validation failed for '{dns_name}': {}", result.error_message),
        });
    }
    if result.status.is_technical_failure() {
        return Err(Resolution {
            code: ResolutionError::DnsTechnicalFailure,
            message: format!("DNS technical failure for '{dns_name}' ({}): {}", result.status.name(), result.error_message),
        });
    }
    if !result.status.is_success() {
        return Err(Resolution {
            code: ResolutionError::ParticipantNotRegistered,
            message: format!("No NAPTR record found for '{dns_name}' ({})", result.status.name()),
        });
    }
    let resolved = resolve_u_naptr(&dns_name, &result.records, SERVICE_META_SMP).ok_or_else(|| Resolution {
        code: ResolutionError::NoMatchingSmpService,
        message: format!("No matching SMP service found for '{dns_name}' with service name '{SERVICE_META_SMP}'"),
    })?;
    if !valid_uri(&resolved) {
        return Err(Resolution { code: ResolutionError::ResolvedUriSyntaxError, message: format!("Resolved SMP URI is not valid: '{resolved}'") });
    }
    Ok(resolved)
}

fn valid_dns_name(name: &str) -> bool {
    name.len() <= 254 && name.split('.').all(|l| !l.is_empty() && l.len() <= 63)
}

/// `new URI (s)`: a scheme, and no character that RFC 2396 forbids.
fn valid_uri(s: &str) -> bool {
    let Some((scheme, _)) = s.split_once(':') else { return !s.is_empty() && !s.chars().any(forbidden_uri_char) };
    scheme.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        && !s.chars().any(forbidden_uri_char)
}

fn forbidden_uri_char(c: char) -> bool {
    c.is_ascii_control() || matches!(c, ' ' | '"' | '<' | '>' | '\\' | '^' | '`' | '{' | '|' | '}')
}

// --- The DNS client: the query dnsjava's ExtendedResolver sends, to the system's name servers.

const TYPE_NAPTR: u16 = 35;
const TYPE_CNAME: u16 = 5;
const DNS_PORT: u16 = 53;

/// `TcpFirstNaptrUrlProvider.helgerQuery`: TCP with one retry and a 4 second timeout; the default
/// mode with two retries and dnsjava's 10 second timeout.
pub struct SystemNaptrQuery;

impl NaptrQuery for SystemNaptrQuery {
    fn run(&self, domain_name: &str, mode: NetworkMode) -> LookupResult {
        let servers: Vec<SocketAddr> = system_name_servers().into_iter().map(|ip| SocketAddr::new(ip, DNS_PORT)).collect();
        if servers.is_empty() {
            return LookupResult::failure(LookupStatus::TryAgain, "no DNS server is configured");
        }
        let (retries, timeout) = match mode {
            NetworkMode::Tcp => (1, Duration::from_secs(4)),
            _ => (2, Duration::from_secs(10)),
        };
        lookup(domain_name, &servers, mode, retries, timeout)
    }
}

/// `Lookup.run` with the given resolvers: CNAMEs followed, NXDOMAIN and empty answers kept apart.
pub fn lookup(domain_name: &str, servers: &[SocketAddr], mode: NetworkMode, retries: u32, timeout: Duration) -> LookupResult {
    let mut name = domain_name.trim_end_matches('.').to_string();
    for _ in 0..16 {
        let response = match exchange(&name, servers, mode, retries, timeout) {
            Ok(r) => r,
            Err(e) => return LookupResult::failure(LookupStatus::TryAgain, &e),
        };
        let parsed = match parse_response(&response) {
            Some(p) => p,
            None => return LookupResult::failure(LookupStatus::TryAgain, "bad response"),
        };
        match parsed.rcode {
            0 => {}
            3 => return LookupResult::failure(LookupStatus::HostNotFound, "host not found"),
            code => return LookupResult::failure(LookupStatus::TryAgain, &format!("SERVFAIL or other error ({code})")),
        }
        if !parsed.naptr.is_empty() {
            return LookupResult::success(parsed.naptr);
        }
        match parsed.cname {
            Some(target) => name = target,
            None => return LookupResult::failure(LookupStatus::TypeNotFound, "type not found"),
        }
    }
    LookupResult::failure(LookupStatus::Unrecoverable, "CNAME loop")
}

fn exchange(name: &str, servers: &[SocketAddr], mode: NetworkMode, retries: u32, timeout: Duration) -> Result<Vec<u8>, String> {
    let id = query_id();
    let query = build_query(id, name, TYPE_NAPTR);
    let mut last = String::from("no answer");
    for _ in 0..=retries {
        for &addr in servers {
            let attempt = match mode {
                NetworkMode::Tcp => tcp_exchange(addr, &query, timeout),
                NetworkMode::Udp => udp_exchange(addr, &query, timeout),
                NetworkMode::UdpTcp => match udp_exchange(addr, &query, timeout) {
                    // A truncated UDP answer is asked again over TCP, as dnsjava does.
                    Ok(r) if r.len() > 2 && r[2] & 0x02 != 0 => tcp_exchange(addr, &query, timeout),
                    other => other,
                },
            };
            match attempt {
                Ok(r) if r.len() >= 2 && u16::from_be_bytes([r[0], r[1]]) == id => return Ok(r),
                Ok(_) => last = "mismatched response id".into(),
                Err(e) => last = e,
            }
        }
    }
    Err(last)
}

fn tcp_exchange(addr: SocketAddr, query: &[u8], timeout: Duration) -> Result<Vec<u8>, String> {
    let mut stream = TcpStream::connect_timeout(&addr, timeout).map_err(|e| e.to_string())?;
    stream.set_read_timeout(Some(timeout)).ok();
    stream.set_write_timeout(Some(timeout)).ok();
    let mut framed = (query.len() as u16).to_be_bytes().to_vec();
    framed.extend_from_slice(query);
    stream.write_all(&framed).map_err(|e| e.to_string())?;
    let mut len = [0u8; 2];
    stream.read_exact(&mut len).map_err(|e| e.to_string())?;
    let mut response = vec![0u8; u16::from_be_bytes(len) as usize];
    stream.read_exact(&mut response).map_err(|e| e.to_string())?;
    Ok(response)
}

fn udp_exchange(addr: SocketAddr, query: &[u8], timeout: Duration) -> Result<Vec<u8>, String> {
    let bind: SocketAddr = if addr.is_ipv4() { "0.0.0.0:0".parse().unwrap() } else { "[::]:0".parse().unwrap() };
    let socket = UdpSocket::bind(bind).map_err(|e| e.to_string())?;
    socket.set_read_timeout(Some(timeout)).ok();
    socket.connect(addr).map_err(|e| e.to_string())?;
    socket.send(query).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; 4096];
    let n = socket.recv(&mut buf).map_err(|e| e.to_string())?;
    buf.truncate(n);
    Ok(buf)
}

/// A query id that differs between queries.
fn query_id() -> u16 {
    use std::sync::atomic::{AtomicU16, Ordering};
    static COUNTER: AtomicU16 = AtomicU16::new(0);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    (nanos as u16) ^ (std::process::id() as u16) ^ COUNTER.fetch_add(0x9E37, Ordering::Relaxed)
}

/// A standard query with recursion desired and an EDNS0 OPT record of 1280 bytes, as dnsjava sends.
pub fn build_query(id: u16, name: &str, qtype: u16) -> Vec<u8> {
    let mut q = Vec::new();
    q.extend_from_slice(&id.to_be_bytes());
    q.extend_from_slice(&[0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 1]);
    for label in name.trim_end_matches('.').split('.') {
        q.push(label.len() as u8);
        q.extend_from_slice(label.as_bytes());
    }
    q.push(0);
    q.extend_from_slice(&qtype.to_be_bytes());
    q.extend_from_slice(&1u16.to_be_bytes());
    // OPT: root name, type 41, UDP size 1280, no flags, no data.
    q.extend_from_slice(&[0, 0, 41, 0x05, 0x00, 0, 0, 0, 0, 0, 0]);
    q
}

struct Parsed {
    rcode: u8,
    naptr: Vec<NaptrRecord>,
    cname: Option<String>,
}

fn read_name(msg: &[u8], mut pos: usize) -> Option<(String, usize)> {
    let mut labels = Vec::new();
    let mut end = None;
    for _ in 0..128 {
        let len = *msg.get(pos)? as usize;
        if len == 0 {
            pos += 1;
            break;
        }
        if len & 0xC0 == 0xC0 {
            let ptr = ((len & 0x3F) << 8) | *msg.get(pos + 1)? as usize;
            end.get_or_insert(pos + 2);
            pos = ptr;
            continue;
        }
        labels.push(String::from_utf8_lossy(msg.get(pos + 1..pos + 1 + len)?).into_owned());
        pos += 1 + len;
    }
    Some((labels.join("."), end.unwrap_or(pos)))
}

fn read_character_string(msg: &[u8], pos: usize) -> Option<(String, usize)> {
    let len = *msg.get(pos)? as usize;
    Some((String::from_utf8_lossy(msg.get(pos + 1..pos + 1 + len)?).into_owned(), pos + 1 + len))
}

fn parse_response(msg: &[u8]) -> Option<Parsed> {
    if msg.len() < 12 {
        return None;
    }
    let rcode = msg[3] & 0x0F;
    let qdcount = u16::from_be_bytes([msg[4], msg[5]]);
    let ancount = u16::from_be_bytes([msg[6], msg[7]]);
    let mut pos = 12;
    for _ in 0..qdcount {
        pos = read_name(msg, pos)?.1 + 4;
    }
    let mut naptr = Vec::new();
    let mut cname = None;
    for _ in 0..ancount {
        let (_, after) = read_name(msg, pos)?;
        let rtype = u16::from_be_bytes([*msg.get(after)?, *msg.get(after + 1)?]);
        let rdlen = u16::from_be_bytes([*msg.get(after + 8)?, *msg.get(after + 9)?]) as usize;
        let rdata = after + 10;
        if rdata + rdlen > msg.len() {
            return None;
        }
        match rtype {
            TYPE_NAPTR => {
                let order = u16::from_be_bytes([msg[rdata], msg[rdata + 1]]);
                let preference = u16::from_be_bytes([msg[rdata + 2], msg[rdata + 3]]);
                let (flags, p) = read_character_string(msg, rdata + 4)?;
                let (service, p) = read_character_string(msg, p)?;
                let (regexp, p) = read_character_string(msg, p)?;
                let (replacement, _) = read_name(msg, p)?;
                naptr.push(NaptrRecord { order, preference, flags, service, regexp, replacement });
            }
            TYPE_CNAME => cname = Some(read_name(msg, rdata)?.0),
            _ => {}
        }
        pos = rdata + rdlen;
    }
    Some(Parsed { rcode, naptr, cname })
}

/// The name servers of the operating system: `/etc/resolv.conf` on Unix, the adapters' DNS servers
/// on Windows, as dnsjava's `ResolverConfig` finds them.
pub fn system_name_servers() -> Vec<IpAddr> {
    #[cfg(windows)]
    {
        windows_name_servers()
    }
    #[cfg(not(windows))]
    {
        std::fs::read_to_string("/etc/resolv.conf").map(|t| parse_resolv_conf(&t)).unwrap_or_default()
    }
}

pub fn parse_resolv_conf(text: &str) -> Vec<IpAddr> {
    text.lines()
        .filter_map(|l| {
            let mut parts = l.split_whitespace();
            (parts.next() == Some("nameserver")).then(|| parts.next()).flatten()
        })
        .filter_map(|a| a.split('%').next().and_then(|a| a.parse().ok()))
        .collect()
}

#[cfg(windows)]
fn windows_name_servers() -> Vec<IpAddr> {
    use windows_sys::Win32::Foundation::ERROR_BUFFER_OVERFLOW;
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_FRIENDLY_NAME, GAA_FLAG_SKIP_MULTICAST, GAA_FLAG_SKIP_UNICAST, GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6};

    let flags = GAA_FLAG_SKIP_UNICAST | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_FRIENDLY_NAME;
    let mut size: u32 = 16 * 1024;
    // u64 elements keep the buffer aligned for the adapter structs.
    let mut buffer: Vec<u64> = Vec::new();
    for _ in 0..4 {
        buffer = vec![0u64; (size as usize).div_ceil(8)];
        // SAFETY: the buffer holds `size` bytes and the API writes at most that many.
        let ret = unsafe { GetAdaptersAddresses(AF_UNSPEC as u32, flags, std::ptr::null(), buffer.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH, &mut size) };
        if ret == ERROR_BUFFER_OVERFLOW {
            continue;
        }
        if ret != 0 {
            return Vec::new();
        }
        break;
    }
    let mut servers = Vec::new();
    let mut adapter = buffer.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
    // SAFETY: the list was filled by GetAdaptersAddresses and lives in `buffer`.
    unsafe {
        while !adapter.is_null() {
            let a = &*adapter;
            if a.OperStatus == IfOperStatusUp {
                let mut dns = a.FirstDnsServerAddress;
                while !dns.is_null() {
                    let sockaddr = (*dns).Address.lpSockaddr;
                    if !sockaddr.is_null() {
                        let ip = match (*sockaddr).sa_family {
                            AF_INET => {
                                let v4 = &*(sockaddr as *const SOCKADDR_IN);
                                Some(IpAddr::from(u32::from_be(v4.sin_addr.S_un.S_addr).to_be_bytes()))
                            }
                            AF_INET6 => {
                                let v6 = &*(sockaddr as *const SOCKADDR_IN6);
                                Some(IpAddr::from(v6.sin6_addr.u.Byte))
                            }
                            _ => None,
                        };
                        // Site-local IPv6 resolvers (fec0::/10) are Windows' unconfigured defaults.
                        if let Some(ip) = ip.filter(|ip| !matches!(ip, IpAddr::V6(v6) if v6.segments()[0] & 0xffc0 == 0xfec0)) {
                            if !servers.contains(&ip) {
                                servers.push(ip);
                            }
                        }
                    }
                    dns = (*dns).Next;
                }
            }
            adapter = a.Next;
        }
    }
    servers
}
