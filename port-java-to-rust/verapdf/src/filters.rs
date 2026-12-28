//! veraPDF's stream filters: `COSFilters`, `COSFilterRegistry` and the decoders behind them.
//!
//! The Java filters hand out blocks of 2048 bytes. A fault ends the reading at the block it is in, so what a broken
//! stream yields is what came before it, and an `Err` where the first read already throws.

use crate::cos::{Obj, Stream};

/// What `getData(DECODE)` gives. `None` is the stream that only ever answers -1: an unknown filter, or parameters
/// that do not match the filters.
pub fn decode(stream: &Stream) -> Vec<u8> {
    decode_checked(stream).unwrap_or_default()
}

/// The decoded bytes, or what a reader gets as an `IOException` while reading them.
pub fn decode_checked(stream: &Stream) -> Result<Vec<u8>, String> {
    let filters = names(&stream.key("Filter"));
    let Some(params) = parameters(&stream.key("DecodeParms"), filters.len()) else { return Ok(Vec::new()) };
    let mut data = stream.raw().to_vec();
    for (filter, param) in filters.iter().zip(params) {
        data = one(filter.as_deref(), &data, &param)?;
    }
    Ok(data)
}

/// `COSFilters.updateFromObject`: a name, or an array of them; anything else is no filter.
pub fn names(filter: &Obj) -> Vec<Option<String>> {
    if let Some(items) = filter.array() { items.iter().map(|x| x.name()).collect() } else { filter.name().map(|n| vec![Some(n)]).unwrap_or_default() }
}

fn parameters(params: &Obj, filters: usize) -> Option<Vec<Obj>> {
    let list: Vec<Obj> = if params.is_dict() {
        vec![params.clone()]
    } else if let Some(items) = params.array() {
        let mut list = Vec::new();
        for item in items.iter() {
            if item.is_dict() {
                list.push(item.clone());
            } else if item.is_empty() || item.is_null() {
                list.push(Obj::Empty);
            } else {
                return None;
            }
        }
        list
    } else {
        return Some(vec![Obj::Empty; filters]);
    };
    (filters == 0 || list.len() == filters).then_some(list)
}

fn one(filter: Option<&str>, data: &[u8], params: &Obj) -> Result<Vec<u8>, String> {
    Ok(match filter {
        Some("Crypt") if matches!(params.key("Name").name().as_deref(), None | Some("Identity")) => data.to_vec(),
        Some("FlateDecode") => predict(&inflate(data)?, params)?,
        Some("LZWDecode") => predict(&lzw(data, params.key("EarlyChange").integer() != Some(0))?, params)?,
        Some("ASCIIHexDecode") => ascii_hex(data)?,
        Some("ASCII85Decode") => ascii85(data)?,
        Some("RunLengthDecode") => run_length(data),
        _ => Vec::new(),
    })
}

/// `java.util.zip.Inflater`: every byte it can give before a fault. Without a zlib header there is none.
fn inflate(data: &[u8]) -> Result<Vec<u8>, String> {
    use flate2::{Decompress, FlushDecompress, Status};
    let mut z = Decompress::new(true);
    let mut out = Vec::with_capacity(data.len().saturating_mul(3).min(1 << 26));
    loop {
        if out.len() == out.capacity() {
            out.reserve(out.len().max(4096));
        }
        let (in_before, out_before) = (z.total_in(), z.total_out());
        let r = z.decompress_vec(&data[z.total_in() as usize..], &mut out, FlushDecompress::None);
        match r {
            Ok(Status::StreamEnd) | Err(_) => return Ok(out),
            Ok(_) if z.total_in() == in_before && z.total_out() == out_before && out.len() < out.capacity() => return Ok(out),
            Ok(_) => {}
        }
    }
}

fn lzw(data: &[u8], early: bool) -> Result<Vec<u8>, String> {
    let fresh = || {
        let mut t: Vec<Vec<u8>> = (0..=255u8).map(|b| vec![b]).collect();
        t.push(Vec::new());
        t.push(Vec::new());
        t
    };
    let mut table = fresh();
    let (mut bit, mut width) = (0usize, 9usize);
    let mut previous: Option<usize> = None;
    let mut out = Vec::new();
    loop {
        if bit + width > data.len() * 8 {
            return Ok(out);
        }
        let word = (bit..bit + width).fold(0usize, |w, b| (w << 1) | usize::from(data[b / 8] >> (7 - b % 8) & 1));
        bit += width;
        match word {
            256 => {
                (table, width, previous) = (fresh(), 9, None);
                continue;
            }
            257 => return Ok(out),
            _ => {}
        }
        let chunk = if word < table.len() {
            let chunk = table[word].clone();
            if let Some(p) = previous
                && table.len() < 4096
            {
                let mut next = table[p].clone();
                next.push(chunk[0]);
                table.push(next);
            }
            chunk
        } else {
            let Some(p) = previous else { return broken(out, "Error in decoding LZW") };
            let mut chunk = table[p].clone();
            chunk.push(chunk[0]);
            if table.len() < 4096 {
                table.push(chunk.clone());
            }
            chunk
        };
        out.extend_from_slice(&chunk);
        width = match table.len() + usize::from(early) {
            2048.. => 12,
            1024.. => 11,
            512.. => 10,
            _ => 9,
        };
        previous = Some(word);
    }
}

/// What a reader has when a filter throws: the whole blocks before the fault. With none, the fault itself.
fn broken(mut out: Vec<u8>, why: &str) -> Result<Vec<u8>, String> {
    out.truncate(out.len() / 2048 * 2048);
    if out.is_empty() { Err(why.to_string()) } else { Ok(out) }
}

fn is_space(b: u8) -> bool {
    matches!(b, 0 | 9 | 10 | 12 | 13 | 32)
}

fn ascii_hex(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(data.len() / 2);
    let mut high: Option<u8> = None;
    for &b in data.iter().filter(|b| !is_space(**b)) {
        if b == b'>' || b == 0xFF {
            break;
        }
        let Some(d) = (b as char).to_digit(16) else { return broken(out, "Can not read ASCII Hex string.") };
        match high.take() {
            None => high = Some(d as u8),
            Some(h) => out.push(h << 4 | d as u8),
        }
    }
    // Java fills the missing digit with the byte 0, which its table reads as white space: 17.
    if let Some(h) = high {
        out.push((h << 4).wrapping_add(17));
    }
    Ok(out)
}

/// `COSFilterASCII85Decode`.
pub fn ascii85(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut group: Vec<u8> = Vec::with_capacity(5);
    let mut flush = |g: &mut Vec<u8>| {
        if g.len() < 2 {
            g.clear();
            return;
        }
        let mut value: i64 = 0;
        for i in 0..5 {
            value = value * 85 + i64::from(g.get(i).map_or(b'u' - b'!', |b| b - b'!'));
        }
        out.extend_from_slice(&(value as u32).to_be_bytes()[..g.len() - 1]);
        g.clear();
    };
    for &b in data.iter().filter(|b| !is_space(**b)) {
        match b {
            b'~' | 0xFF => break,
            b'z' => {
                // The Java reader starts the next group with as many zeros as came before the `z`.
                let before = group.len();
                group.resize(5, b'!');
                flush(&mut group);
                group.resize(before, b'!');
            }
            b'!'..=b'u' => {
                group.push(b);
                if group.len() == 5 {
                    flush(&mut group);
                }
            }
            _ => return broken(out, "Can not read ASCII85 string."),
        }
    }
    flush(&mut group);
    Ok(out)
}

/// `RunLengthDecode`. The byte 128 repeats the next one 129 times: the Java class does not know an end mark.
fn run_length(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < data.len() {
        let b = data[i] as i8;
        i += 1;
        if b >= 0 {
            let n = b as usize + 1;
            let Some(run) = data.get(i..i + n) else { break };
            out.extend_from_slice(run);
            i += n;
        } else {
            let Some(&v) = data.get(i) else { break };
            out.resize(out.len() + (1 - i32::from(b)) as usize, v);
            i += 1;
        }
    }
    out
}

fn predict(data: &[u8], params: &Obj) -> Result<Vec<u8>, String> {
    let number = |key: &str, default: i64| if params.known(key) { params.key(key).integer().ok_or("Predictor") } else { Ok(default) };
    let predictor = number("Predictor", 1)? as i8;
    if predictor == 1 {
        return Ok(data.to_vec());
    }
    let (colors, bits, columns) = (number("Colors", 1)?, number("BitsPerComponent", 8)?, number("Columns", 1)?);
    let char_bits = colors.max(0) * bits.max(0);
    let per_char = ((char_bits + 7) / 8) as usize;
    let line = ((columns.max(0) * char_bits + 7) / 8) as usize;
    if line == 0 || line > 1 << 28 {
        return Ok(Vec::new());
    }
    let mut out = Vec::with_capacity(data.len());
    let mut previous = vec![0u8; line];
    let mut at = 0;
    while at < data.len() {
        let mut kind = predictor;
        if predictor >= 10 {
            kind = (data[at] as i8).wrapping_add(10);
            at += 1;
        }
        let Some(raw) = data.get(at..at + line) else { break };
        at += line;
        let mut now = raw.to_vec();
        match kind {
            2 if bits == 16 => {
                for i in (0..line.saturating_sub(1)).step_by(2) {
                    let v = (i32::from(now[i] as i8) << 8) + i32::from(now[i + 1] as i8);
                    let left = if i >= per_char { (i32::from(now[i - per_char] as i8) << 8) + i32::from(now[i - per_char + 1] as i8) } else { 0 };
                    now[i] = ((v + left) >> 8) as u8;
                    now[i + 1] = (v + left) as u8;
                }
            }
            2 if bits != 8 => return broken(out, "bits per component can't be processed."),
            2 | 11 => (per_char..line).for_each(|i| now[i] = now[i].wrapping_add(now[i - per_char])),
            12 => (0..line).for_each(|i| now[i] = now[i].wrapping_add(previous[i])),
            13 => {
                for i in 0..line {
                    let left = if i >= per_char { u32::from(now[i - per_char]) } else { 0 };
                    now[i] = now[i].wrapping_add(((left + u32::from(previous[i])) / 2) as u8);
                }
            }
            14 => {
                for i in 0..line {
                    let left = if i >= per_char { i32::from(now[i - per_char]) } else { 0 };
                    let up = i32::from(previous[i]);
                    let corner = if i >= per_char { i32::from(previous[i - per_char]) } else { 0 };
                    let p = left + up - corner;
                    let (a, b, c) = ((p - left).abs(), (p - up).abs(), (p - corner).abs());
                    let best = if a <= b && a <= c {
                        left
                    } else if b <= c {
                        up
                    } else {
                        corner
                    };
                    now[i] = now[i].wrapping_add(best as u8);
                }
            }
            _ => {}
        }
        out.extend_from_slice(&now);
        previous = now;
    }
    Ok(out)
}
