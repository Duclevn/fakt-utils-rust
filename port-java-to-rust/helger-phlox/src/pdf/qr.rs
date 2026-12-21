//! The QR code of phlox's `PhloxQrCodeGenerator`: ZXing's `QRCodeWriter` with error correction
//! level M, UTF-8 (so byte mode carries an ECI), the default quiet zone of four modules, drawn
//! with eight pixels a module. The mask is chosen with ZXing's penalty rules, so the code looks
//! the same as the Java one.

/// Per version (level M): alignment pattern centres, EC codewords per block, blocks (count, data codewords).
const VERSIONS: [(u32, &[usize], usize, &[(usize, usize)]); 40] = [
    (1, &[], 10, &[(1, 16)]),
    (2, &[6, 18], 16, &[(1, 28)]),
    (3, &[6, 22], 26, &[(1, 44)]),
    (4, &[6, 26], 18, &[(2, 32)]),
    (5, &[6, 30], 24, &[(2, 43)]),
    (6, &[6, 34], 16, &[(4, 27)]),
    (7, &[6, 22, 38], 18, &[(4, 31)]),
    (8, &[6, 24, 42], 22, &[(2, 38), (2, 39)]),
    (9, &[6, 26, 46], 22, &[(3, 36), (2, 37)]),
    (10, &[6, 28, 50], 26, &[(4, 43), (1, 44)]),
    (11, &[6, 30, 54], 30, &[(1, 50), (4, 51)]),
    (12, &[6, 32, 58], 22, &[(6, 36), (2, 37)]),
    (13, &[6, 34, 62], 22, &[(8, 37), (1, 38)]),
    (14, &[6, 26, 46, 66], 24, &[(4, 40), (5, 41)]),
    (15, &[6, 26, 48, 70], 24, &[(5, 41), (5, 42)]),
    (16, &[6, 26, 50, 74], 28, &[(7, 45), (3, 46)]),
    (17, &[6, 30, 54, 78], 28, &[(10, 46), (1, 47)]),
    (18, &[6, 30, 56, 82], 26, &[(9, 43), (4, 44)]),
    (19, &[6, 30, 58, 86], 26, &[(3, 44), (11, 45)]),
    (20, &[6, 34, 62, 90], 26, &[(3, 41), (13, 42)]),
    (21, &[6, 28, 50, 72, 94], 26, &[(17, 42)]),
    (22, &[6, 26, 50, 74, 98], 28, &[(17, 46)]),
    (23, &[6, 30, 54, 78, 102], 28, &[(4, 47), (14, 48)]),
    (24, &[6, 28, 54, 80, 106], 28, &[(6, 45), (14, 46)]),
    (25, &[6, 32, 58, 84, 110], 28, &[(8, 47), (13, 48)]),
    (26, &[6, 30, 58, 86, 114], 28, &[(19, 46), (4, 47)]),
    (27, &[6, 34, 62, 90, 118], 28, &[(22, 45), (3, 46)]),
    (28, &[6, 26, 50, 74, 98, 122], 28, &[(3, 45), (23, 46)]),
    (29, &[6, 30, 54, 78, 102, 126], 28, &[(21, 45), (7, 46)]),
    (30, &[6, 26, 52, 78, 104, 130], 28, &[(19, 47), (10, 48)]),
    (31, &[6, 30, 56, 82, 108, 134], 28, &[(2, 46), (29, 47)]),
    (32, &[6, 34, 60, 86, 112, 138], 28, &[(10, 46), (23, 47)]),
    (33, &[6, 30, 58, 86, 114, 142], 28, &[(14, 46), (21, 47)]),
    (34, &[6, 34, 62, 90, 118, 146], 28, &[(14, 46), (23, 47)]),
    (35, &[6, 30, 54, 78, 102, 126, 150], 28, &[(12, 47), (26, 48)]),
    (36, &[6, 24, 50, 76, 102, 128, 154], 28, &[(6, 47), (34, 48)]),
    (37, &[6, 28, 54, 80, 106, 132, 158], 28, &[(29, 46), (14, 47)]),
    (38, &[6, 32, 58, 84, 110, 136, 162], 28, &[(13, 46), (32, 47)]),
    (39, &[6, 26, 54, 82, 110, 138, 166], 28, &[(40, 47), (7, 48)]),
    (40, &[6, 30, 58, 86, 114, 142, 170], 28, &[(18, 47), (31, 48)]),
];

const ALNUM: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:";

struct Bits {
    v: Vec<bool>,
}

impl Bits {
    fn push(&mut self, value: u32, n: usize) {
        for i in (0..n).rev() {
            self.v.push((value >> i) & 1 == 1);
        }
    }
    fn size_in_bytes(&self) -> usize {
        self.v.len().div_ceil(8)
    }
}

fn total_codewords(ver: usize) -> usize {
    let (_, _, ec, blocks) = VERSIONS[ver - 1];
    blocks.iter().map(|(c, d)| c * (d + ec)).sum()
}

fn num_data_bytes(ver: usize) -> usize {
    let (_, _, _, blocks) = VERSIONS[ver - 1];
    blocks.iter().map(|(c, d)| c * d).sum()
}

fn num_blocks(ver: usize) -> usize {
    VERSIONS[ver - 1].3.iter().map(|(c, _)| c).sum()
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Numeric,
    Alnum,
    Byte,
}

impl Mode {
    fn bits(self) -> u32 {
        match self {
            Mode::Numeric => 1,
            Mode::Alnum => 2,
            Mode::Byte => 4,
        }
    }
    fn count_bits(self, ver: usize) -> usize {
        let i = if ver <= 9 { 0 } else if ver <= 26 { 1 } else { 2 };
        match self {
            Mode::Numeric => [10, 12, 14][i],
            Mode::Alnum => [9, 11, 13][i],
            Mode::Byte => [8, 16, 16][i],
        }
    }
}

fn choose_mode(s: &str) -> Mode {
    let mut num = false;
    let mut alnum = false;
    for c in s.encode_utf16() {
        if (b'0' as u16..=b'9' as u16).contains(&c) {
            num = true;
        } else if c < 0x60 && ALNUM.contains(&(c as u8)) {
            alnum = true;
        } else {
            return Mode::Byte;
        }
    }
    if alnum {
        Mode::Alnum
    } else if num {
        Mode::Numeric
    } else {
        Mode::Byte
    }
}

fn will_fit(bits: usize, ver: usize) -> bool {
    num_data_bytes(ver) >= bits.div_ceil(8)
}

fn choose_version(bits: usize) -> Option<usize> {
    (1..=40).find(|&v| will_fit(bits, v))
}

// GF(256) with the QR polynomial 0x011D.
struct Gf {
    exp: [u8; 512],
    log: [u8; 256],
}

impl Gf {
    fn new() -> Self {
        let mut exp = [0u8; 512];
        let mut log = [0u8; 256];
        let mut x: u32 = 1;
        for i in 0..256 {
            exp[i] = x as u8;
            x <<= 1;
            if x >= 256 {
                x ^= 0x011D;
            }
        }
        for i in 256..512 {
            exp[i] = exp[i - 256];
        }
        for i in 0..255 {
            log[exp[i] as usize] = i as u8;
        }
        Gf { exp, log }
    }
    fn mul(&self, a: u8, b: u8) -> u8 {
        if a == 0 || b == 0 {
            0
        } else {
            self.exp[(self.log[a as usize] as usize + self.log[b as usize] as usize) % 255]
        }
    }
}

fn ec_bytes(gf: &Gf, data: &[u8], n: usize) -> Vec<u8> {
    // Generator polynomial (x - a^0)(x - a^1)...(x - a^(n-1)), highest coefficient first.
    let mut genpoly = vec![1u8];
    for i in 0..n {
        let mut next = vec![0u8; genpoly.len() + 1];
        for (j, &g) in genpoly.iter().enumerate() {
            next[j] ^= g;
            next[j + 1] ^= gf.mul(g, gf.exp[i]);
        }
        genpoly = next;
    }
    let mut rem = vec![0u8; n];
    for &d in data {
        let factor = d ^ rem[0];
        rem.remove(0);
        rem.push(0);
        for k in 0..n {
            rem[k] ^= gf.mul(genpoly[k + 1], factor);
        }
    }
    rem
}

const PDP: [[u8; 7]; 7] = [
    [1, 1, 1, 1, 1, 1, 1],
    [1, 0, 0, 0, 0, 0, 1],
    [1, 0, 1, 1, 1, 0, 1],
    [1, 0, 1, 1, 1, 0, 1],
    [1, 0, 1, 1, 1, 0, 1],
    [1, 0, 0, 0, 0, 0, 1],
    [1, 1, 1, 1, 1, 1, 1],
];
const PAP: [[u8; 5]; 5] = [[1, 1, 1, 1, 1], [1, 0, 0, 0, 1], [1, 0, 1, 0, 1], [1, 0, 0, 0, 1], [1, 1, 1, 1, 1]];
const TYPE_INFO_COORDINATES: [(usize, usize); 15] = [
    (8, 0),
    (8, 1),
    (8, 2),
    (8, 3),
    (8, 4),
    (8, 5),
    (8, 7),
    (8, 8),
    (7, 8),
    (5, 8),
    (4, 8),
    (3, 8),
    (2, 8),
    (1, 8),
    (0, 8),
];

struct Matrix {
    n: usize,
    v: Vec<i8>,
}

impl Matrix {
    fn get(&self, x: usize, y: usize) -> i8 {
        self.v[y * self.n + x]
    }
    fn set(&mut self, x: usize, y: usize, b: i8) {
        self.v[y * self.n + x] = b;
    }
}

fn msb(v: u32) -> u32 {
    32 - v.leading_zeros()
}

fn bch(mut value: u32, poly: u32) -> u32 {
    let m = msb(poly);
    value <<= m - 1;
    while msb(value) >= m {
        value ^= poly << (msb(value) - m);
    }
    value
}

fn mask_bit(mask: usize, x: usize, y: usize) -> bool {
    let inter = match mask {
        0 => (y + x) & 1,
        1 => y & 1,
        2 => x % 3,
        3 => (y + x) % 3,
        4 => ((y / 2) + (x / 3)) & 1,
        5 => {
            let t = y * x;
            (t & 1) + (t % 3)
        }
        6 => {
            let t = y * x;
            ((t & 1) + (t % 3)) & 1
        }
        _ => {
            let t = y * x;
            ((t % 3) + ((y + x) & 1)) & 1
        }
    };
    inter == 0
}

fn build(bits: &[bool], ver: usize, mask: usize, m: &mut Matrix) {
    let n = m.n;
    m.v.iter_mut().for_each(|c| *c = -1);
    for (xs, ys) in [(0, 0), (n - 7, 0), (0, n - 7)] {
        for y in 0..7 {
            for x in 0..7 {
                m.set(xs + x, ys + y, PDP[y][x] as i8);
            }
        }
    }
    for x in 0..8 {
        m.set(x, 7, 0);
        m.set(n - 8 + x, 7, 0);
        m.set(x, n - 8, 0);
    }
    for y in 0..7 {
        m.set(7, y, 0);
        m.set(n - 8, y, 0);
        m.set(7, n - 7 + y, 0);
    }
    m.set(8, n - 8, 1);
    if ver >= 2 {
        let coords = VERSIONS[ver - 1].1;
        for &y in coords {
            for &x in coords {
                if m.get(x, y) == -1 {
                    for dy in 0..5 {
                        for dx in 0..5 {
                            m.set(x - 2 + dx, y - 2 + dy, PAP[dy][dx] as i8);
                        }
                    }
                }
            }
        }
    }
    for i in 8..n - 8 {
        let b = ((i + 1) % 2) as i8;
        if m.get(i, 6) == -1 {
            m.set(i, 6, b);
        }
        if m.get(6, i) == -1 {
            m.set(6, i, b);
        }
    }
    // Type info: level M is 0b00.
    let type_info = mask as u32;
    let bits15 = ((type_info << 10) | bch(type_info, 0x537)) ^ 0x5412;
    for i in 0..15 {
        let bit = ((bits15 >> i) & 1) as i8;
        let (x1, y1) = TYPE_INFO_COORDINATES[i];
        m.set(x1, y1, bit);
        if i < 8 {
            m.set(n - i - 1, 8, bit);
        } else {
            m.set(8, n - 7 + (i - 8), bit);
        }
    }
    if ver >= 7 {
        let vb = ((ver as u32) << 12) | bch(ver as u32, 0x1f25);
        let mut idx: i32 = 17;
        for i in 0..6 {
            for j in 0..3 {
                let bit = ((vb >> (17 - idx)) & 1) as i8;
                idx -= 1;
                m.set(i, n - 11 + j, bit);
                m.set(n - 11 + j, i, bit);
            }
        }
    }
    let mut bi = 0;
    let mut dir: isize = -1;
    let mut x: isize = n as isize - 1;
    let mut y: isize = n as isize - 1;
    while x > 0 {
        if x == 6 {
            x -= 1;
        }
        while y >= 0 && (y as usize) < n {
            for i in 0..2 {
                let xx = (x - i) as usize;
                if m.get(xx, y as usize) != -1 {
                    continue;
                }
                let mut b = if bi < bits.len() {
                    bi += 1;
                    bits[bi - 1]
                } else {
                    false
                };
                if mask_bit(mask, xx, y as usize) {
                    b = !b;
                }
                m.set(xx, y as usize, b as i8);
            }
            y += dir;
        }
        dir = -dir;
        y += dir;
        x -= 2;
    }
}

fn penalty(m: &Matrix) -> u32 {
    let n = m.n;
    let mut p = 0u32;
    for horiz in [true, false] {
        for i in 0..n {
            let mut same = 0u32;
            let mut prev = -2i8;
            for j in 0..n {
                let b = if horiz { m.get(j, i) } else { m.get(i, j) };
                if b == prev {
                    same += 1;
                } else {
                    if same >= 5 {
                        p += 3 + (same - 5);
                    }
                    same = 1;
                    prev = b;
                }
            }
            if same >= 5 {
                p += 3 + (same - 5);
            }
        }
    }
    let mut r2 = 0;
    for y in 0..n - 1 {
        for x in 0..n - 1 {
            let v = m.get(x, y);
            if v == m.get(x + 1, y) && v == m.get(x, y + 1) && v == m.get(x + 1, y + 1) {
                r2 += 1;
            }
        }
    }
    p += 3 * r2;
    let white_h = |y: usize, from: isize, to: isize| -> bool {
        if from < 0 || (n as isize) < to {
            return false;
        }
        (from..to).all(|i| m.get(i as usize, y) != 1)
    };
    let white_v = |x: usize, from: isize, to: isize| -> bool {
        if from < 0 || (n as isize) < to {
            return false;
        }
        (from..to).all(|i| m.get(x, i as usize) != 1)
    };
    let pat = [1, 0, 1, 1, 1, 0, 1];
    let mut r3 = 0;
    for y in 0..n {
        for x in 0..n {
            if x + 6 < n
                && (0..7).all(|k| m.get(x + k, y) == pat[k])
                && (white_h(y, x as isize - 4, x as isize) || white_h(y, x as isize + 7, x as isize + 11))
            {
                r3 += 1;
            }
            if y + 6 < n
                && (0..7).all(|k| m.get(x, y + k) == pat[k])
                && (white_v(x, y as isize - 4, y as isize) || white_v(x, y as isize + 7, y as isize + 11))
            {
                r3 += 1;
            }
        }
    }
    p += 40 * r3;
    let dark = m.v.iter().filter(|&&c| c == 1).count() as i64;
    let total = (n * n) as i64;
    p += (((dark * 2 - total).abs() * 10 / total) * 10) as u32;
    p
}

/// The modules of the QR code of `text`, without the quiet zone (`true` is dark), or `None` when
/// the text does not fit.
pub fn encode(text: &str) -> Option<(usize, Vec<bool>)> {
    let mode = choose_mode(text);
    let mut header = Bits { v: Vec::new() };
    if mode == Mode::Byte {
        // ECI 26: UTF-8.
        header.push(7, 4);
        header.push(26, 8);
    }
    header.push(mode.bits(), 4);
    let mut data = Bits { v: Vec::new() };
    match mode {
        Mode::Numeric => {
            let d: Vec<u32> = text.bytes().map(|b| (b - b'0') as u32).collect();
            let mut i = 0;
            while i < d.len() {
                if i + 2 < d.len() {
                    data.push(d[i] * 100 + d[i + 1] * 10 + d[i + 2], 10);
                    i += 3;
                } else if i + 1 < d.len() {
                    data.push(d[i] * 10 + d[i + 1], 7);
                    i += 2;
                } else {
                    data.push(d[i], 4);
                    i += 1;
                }
            }
        }
        Mode::Alnum => {
            let d: Vec<u32> = text.bytes().map(|b| ALNUM.iter().position(|&a| a == b).unwrap() as u32).collect();
            let mut i = 0;
            while i < d.len() {
                if i + 1 < d.len() {
                    data.push(d[i] * 45 + d[i + 1], 11);
                    i += 2;
                } else {
                    data.push(d[i], 6);
                    i += 1;
                }
            }
        }
        Mode::Byte => {
            for b in text.bytes() {
                data.push(b as u32, 8);
            }
        }
    }
    let needed = |ver: usize| header.v.len() + mode.count_bits(ver) + data.v.len();
    let provisional = choose_version(needed(1))?;
    let ver = choose_version(needed(provisional))?;
    let mut all = Bits { v: header.v.clone() };
    let letters = if mode == Mode::Byte { data.size_in_bytes() } else { text.len() };
    if letters >= (1 << mode.count_bits(ver)) {
        return None;
    }
    all.push(letters as u32, mode.count_bits(ver));
    all.v.extend_from_slice(&data.v);
    let ndata = num_data_bytes(ver);
    let cap = ndata * 8;
    if all.v.len() > cap {
        return None;
    }
    for _ in 0..4 {
        if all.v.len() < cap {
            all.v.push(false);
        }
    }
    while all.v.len() % 8 != 0 {
        all.v.push(false);
    }
    let pad = ndata - all.size_in_bytes();
    for i in 0..pad {
        all.push(if i & 1 == 0 { 0xEC } else { 0x11 }, 8);
    }
    let bytes: Vec<u8> = all.v.chunks(8).map(|c| c.iter().fold(0u8, |a, &b| (a << 1) | b as u8)).collect();
    // Interleave with the EC bytes.
    let total = total_codewords(ver);
    let nb = num_blocks(ver);
    let g2 = total % nb;
    let g1 = nb - g2;
    let data1 = ndata / nb;
    let ec = total / nb - data1;
    let gf = Gf::new();
    let mut blocks = Vec::new();
    let mut off = 0;
    for i in 0..nb {
        let size = if i < g1 { data1 } else { data1 + 1 };
        let d = bytes[off..off + size].to_vec();
        let e = ec_bytes(&gf, &d, ec);
        blocks.push((d, e));
        off += size;
    }
    let mut fin = Bits { v: Vec::new() };
    let maxd = blocks.iter().map(|b| b.0.len()).max().unwrap_or(0);
    for i in 0..maxd {
        for b in &blocks {
            if i < b.0.len() {
                fin.push(b.0[i] as u32, 8);
            }
        }
    }
    for i in 0..ec {
        for b in &blocks {
            fin.push(b.1[i] as u32, 8);
        }
    }
    let n = 17 + 4 * ver;
    let mut m = Matrix { n, v: vec![-1; n * n] };
    let mut best = 0;
    let mut min = u32::MAX;
    for mask in 0..8 {
        build(&fin.v, ver, mask, &mut m);
        let p = penalty(&m);
        if p < min {
            min = p;
            best = mask;
        }
    }
    build(&fin.v, ver, best, &mut m);
    Some((n, m.v.iter().map(|&c| c == 1).collect()))
}

/// The QR code as an RGB image: four modules of quiet zone, eight pixels a module.
pub fn image(text: &str) -> Option<helger_pdflayout::pdf::RgbImage> {
    let (n, modules) = encode(text)?;
    let full = n + 8;
    let px = full * 8;
    let mut rgb = vec![255u8; px * px * 3];
    for y in 0..px {
        for x in 0..px {
            let (mx, my) = (x / 8, y / 8);
            let dark = mx >= 4 && my >= 4 && mx < n + 4 && my < n + 4 && modules[(my - 4) * n + (mx - 4)];
            if dark {
                let o = (y * px + x) * 3;
                rgb[o] = 0;
                rgb[o + 1] = 0;
                rgb[o + 2] = 0;
            }
        }
    }
    Some(helger_pdflayout::pdf::RgbImage { width: px as u32, height: px as u32, rgb })
}
