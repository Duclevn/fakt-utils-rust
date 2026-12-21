//! TrueType fonts as ph-pdf-layout's `LoadedFont` sees them through PDFBox.
//!
//! PDFBox embeds a TrueType font as a CID font with the identity encoding, so a code point is
//! drawn as its glyph id. The line height is the height of the font bounding box (`head`), the
//! descent is the `hhea` descender, both scaled to 1000 units per em, and the width of a code
//! point is its advance width. A code point that the font lacks is drawn as the fallback `?`.

use std::collections::{BTreeMap, BTreeSet};

/// A parsed TrueType font.
#[derive(Debug)]
pub struct LoadedFont {
    data: &'static [u8],
    tables: BTreeMap<[u8; 4], (usize, usize)>,
    units_per_em: u16,
    bbox: [i16; 4],
    ascender: i16,
    descender: i16,
    cap_height: i16,
    italic_angle: f32,
    flags: u32,
    num_glyphs: u16,
    advances: Vec<u16>,
    cmap: BTreeMap<u32, u16>,
    fallback_gid: u16,
    fallback_cp: u32,
    post_script_name: String,
    long_loca: bool,
}

fn u16_at(d: &[u8], o: usize) -> u16 {
    u16::from_be_bytes([d[o], d[o + 1]])
}
fn i16_at(d: &[u8], o: usize) -> i16 {
    i16::from_be_bytes([d[o], d[o + 1]])
}
fn u32_at(d: &[u8], o: usize) -> u32 {
    u32::from_be_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

impl LoadedFont {
    /// Parses a TrueType font. The font must have the tables that PDF embedding needs.
    pub fn parse(data: &'static [u8], fallback: char) -> Result<Self, String> {
        if data.len() < 12 {
            return Err("font file too short".into());
        }
        let n = u16_at(data, 4) as usize;
        let mut tables = BTreeMap::new();
        for i in 0..n {
            let o = 12 + 16 * i;
            let tag = [data[o], data[o + 1], data[o + 2], data[o + 3]];
            let off = u32_at(data, o + 8) as usize;
            let len = u32_at(data, o + 12) as usize;
            if off + len > data.len() {
                return Err("font table out of range".into());
            }
            tables.insert(tag, (off, len));
        }
        let t = |tag: &[u8; 4]| tables.get(tag).copied().ok_or_else(|| format!("font has no {} table", String::from_utf8_lossy(tag)));
        let (head, _) = t(b"head")?;
        let units_per_em = u16_at(data, head + 18);
        let bbox = [i16_at(data, head + 36), i16_at(data, head + 38), i16_at(data, head + 40), i16_at(data, head + 42)];
        let long_loca = i16_at(data, head + 50) == 1;
        let (hhea, _) = t(b"hhea")?;
        let ascender = i16_at(data, hhea + 4);
        let descender = i16_at(data, hhea + 6);
        let num_h_metrics = u16_at(data, hhea + 34) as usize;
        let (maxp, _) = t(b"maxp")?;
        let num_glyphs = u16_at(data, maxp + 4);
        let (hmtx, _) = t(b"hmtx")?;
        let mut advances = Vec::with_capacity(num_glyphs as usize);
        let mut last = 0u16;
        for g in 0..num_glyphs as usize {
            if g < num_h_metrics {
                last = u16_at(data, hmtx + 4 * g);
            }
            advances.push(last);
        }
        let mut cap_height = 0;
        if let Some(&(os2, len)) = tables.get(b"OS/2")
            && len >= 90
        {
            cap_height = i16_at(data, os2 + 88);
        }
        let mut italic_angle = 0f32;
        let mut fixed_pitch = false;
        if let Some(&(post, _)) = tables.get(b"post") {
            let fixed = u32_at(data, post + 4) as i32;
            italic_angle = fixed as f32 / 65536.0;
            fixed_pitch = u32_at(data, post + 12) != 0;
        }
        let cmap = parse_cmap(data, t(b"cmap")?.0)?;
        let post_script_name = parse_name(data, tables.get(b"name").copied()).unwrap_or_else(|| "Font".into());
        let fallback_cp = fallback as u32;
        let fallback_gid = cmap.get(&fallback_cp).copied().unwrap_or(0);
        // The flags PDFBox's TrueTypeEmbedder sets: symbolic, italic, fixed pitch.
        let mut flags = 4u32;
        if italic_angle != 0.0 {
            flags |= 64;
        }
        if fixed_pitch {
            flags |= 1;
        }
        Ok(LoadedFont {
            data,
            tables,
            units_per_em,
            bbox,
            ascender,
            descender,
            cap_height,
            italic_angle,
            flags,
            num_glyphs,
            advances,
            cmap,
            fallback_gid,
            fallback_cp,
            post_script_name,
            long_loca,
        })
    }

    fn scale(&self, v: f32) -> f32 {
        if self.units_per_em == 1000 { v } else { v * 1000f32 / self.units_per_em as f32 }
    }

    /// The glyph and the code point that are drawn for a code point (the fallback when missing).
    pub fn encode(&self, cp: u32) -> (u16, u32) {
        match self.cmap.get(&cp) {
            Some(&g) if g != 0 => (g, cp),
            _ => (self.fallback_gid, self.fallback_cp),
        }
    }

    /// The width of a code point in 1000 units per em, as `LoadedFont._getCodePointWidth`.
    pub fn code_point_width(&self, cp: u32) -> f32 {
        let (gid, _) = self.encode(cp);
        self.scale(self.advances.get(gid as usize).copied().unwrap_or(0) as f32)
    }

    /// `LoadedFont.getStringWidth`: the sum of the code point widths, scaled to the font size.
    pub fn string_width(&self, s: &str, font_size: f32) -> f32 {
        let mut w = 0f32;
        for c in s.chars() {
            w += self.code_point_width(c as u32);
        }
        w * font_size / 1000f32
    }

    /// `LoadedFont.getTextHeight`: the height of the font bounding box.
    pub fn text_height(&self, font_size: f32) -> f32 {
        let h = self.scale(self.bbox[3] as f32) - self.scale(self.bbox[1] as f32);
        h * font_size / 1000f32
    }

    /// `LoadedFont.getDescent`: the (negative) descender.
    pub fn descent(&self, font_size: f32) -> f32 {
        self.scale(self.descender as f32) * font_size / 1000f32
    }

    pub fn post_script_name(&self) -> &str {
        &self.post_script_name
    }

    pub fn advance(&self, gid: u16) -> f32 {
        self.scale(self.advances.get(gid as usize).copied().unwrap_or(0) as f32)
    }

    pub fn bbox_scaled(&self) -> [f32; 4] {
        [
            self.scale(self.bbox[0] as f32),
            self.scale(self.bbox[1] as f32),
            self.scale(self.bbox[2] as f32),
            self.scale(self.bbox[3] as f32),
        ]
    }

    pub fn ascent_scaled(&self) -> f32 {
        self.scale(self.ascender as f32)
    }
    pub fn descent_scaled(&self) -> f32 {
        self.scale(self.descender as f32)
    }
    pub fn cap_height_scaled(&self) -> f32 {
        self.scale(self.cap_height as f32)
    }
    pub fn italic_angle(&self) -> f32 {
        self.italic_angle
    }
    pub fn flags(&self) -> u32 {
        self.flags
    }

    fn glyph_range(&self, gid: u16) -> Option<(usize, usize)> {
        let (loca, _) = *self.tables.get(b"loca")?;
        let (glyf, glyf_len) = *self.tables.get(b"glyf")?;
        let g = gid as usize;
        let (a, b) = if self.long_loca {
            (u32_at(self.data, loca + 4 * g) as usize, u32_at(self.data, loca + 4 * g + 4) as usize)
        } else {
            (u16_at(self.data, loca + 2 * g) as usize * 2, u16_at(self.data, loca + 2 * g + 2) as usize * 2)
        };
        if b < a || b > glyf_len {
            return None;
        }
        Some((glyf + a, b - a))
    }

    /// A copy of the font that keeps only the outlines of the given glyphs (and the parts of
    /// composite glyphs). The glyph ids stay the same, so the content can draw glyph ids.
    pub fn subset(&self, used: &BTreeSet<u16>) -> Vec<u8> {
        let mut keep: BTreeSet<u16> = used.clone();
        keep.insert(0);
        let mut todo: Vec<u16> = keep.iter().copied().collect();
        while let Some(g) = todo.pop() {
            if let Some((off, len)) = self.glyph_range(g)
                && len >= 10
                && i16_at(self.data, off) < 0
            {
                let mut p = off + 10;
                loop {
                    let flags = u16_at(self.data, p);
                    let comp = u16_at(self.data, p + 2);
                    if keep.insert(comp) {
                        todo.push(comp);
                    }
                    p += 4;
                    p += if flags & 1 != 0 { 4 } else { 2 };
                    if flags & 8 != 0 {
                        p += 2;
                    } else if flags & 0x40 != 0 {
                        p += 4;
                    } else if flags & 0x80 != 0 {
                        p += 8;
                    }
                    if flags & 0x20 == 0 {
                        break;
                    }
                }
            }
        }
        let mut glyf = Vec::new();
        let mut loca = Vec::with_capacity((self.num_glyphs as usize + 1) * 4);
        for g in 0..self.num_glyphs {
            loca.extend_from_slice(&(glyf.len() as u32).to_be_bytes());
            if keep.contains(&g)
                && let Some((off, len)) = self.glyph_range(g)
            {
                glyf.extend_from_slice(&self.data[off..off + len]);
                while glyf.len() % 4 != 0 {
                    glyf.push(0);
                }
            }
        }
        loca.extend_from_slice(&(glyf.len() as u32).to_be_bytes());
        let mut out_tables: Vec<([u8; 4], Vec<u8>)> = Vec::new();
        for tag in [b"cvt ", b"fpgm", b"glyf", b"head", b"hhea", b"hmtx", b"loca", b"maxp", b"prep"] {
            let body = match tag {
                b"glyf" => glyf.clone(),
                b"loca" => loca.clone(),
                b"head" => {
                    let Some(&(o, l)) = self.tables.get(tag) else { continue };
                    let mut h = self.data[o..o + l].to_vec();
                    h[8..12].copy_from_slice(&[0, 0, 0, 0]);
                    h[50..52].copy_from_slice(&1i16.to_be_bytes());
                    h
                }
                _ => {
                    let Some(&(o, l)) = self.tables.get(tag) else { continue };
                    self.data[o..o + l].to_vec()
                }
            };
            out_tables.push((*tag, body));
        }
        write_font(out_tables)
    }
}

fn checksum(d: &[u8]) -> u32 {
    let mut sum = 0u32;
    let mut i = 0;
    while i < d.len() {
        let mut w = [0u8; 4];
        for (k, b) in d[i..d.len().min(i + 4)].iter().enumerate() {
            w[k] = *b;
        }
        sum = sum.wrapping_add(u32::from_be_bytes(w));
        i += 4;
    }
    sum
}

fn write_font(tables: Vec<([u8; 4], Vec<u8>)>) -> Vec<u8> {
    let n = tables.len() as u16;
    let mut sel = 0u16;
    while (1u16 << (sel + 1)) <= n {
        sel += 1;
    }
    let range = (1u16 << sel) * 16;
    let mut out = Vec::new();
    out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    out.extend_from_slice(&n.to_be_bytes());
    out.extend_from_slice(&range.to_be_bytes());
    out.extend_from_slice(&sel.to_be_bytes());
    out.extend_from_slice(&(n * 16 - range).to_be_bytes());
    let mut offset = 12 + 16 * tables.len();
    let mut head_pos = None;
    let mut bodies = Vec::new();
    for (tag, body) in &tables {
        out.extend_from_slice(tag);
        out.extend_from_slice(&checksum(body).to_be_bytes());
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(body.len() as u32).to_be_bytes());
        if tag == b"head" {
            head_pos = Some(offset);
        }
        let mut b = body.clone();
        while b.len() % 4 != 0 {
            b.push(0);
        }
        offset += b.len();
        bodies.push(b);
    }
    for b in bodies {
        out.extend_from_slice(&b);
    }
    if let Some(p) = head_pos {
        let adj = 0xB1B0_AFBAu32.wrapping_sub(checksum(&out));
        out[p + 8..p + 12].copy_from_slice(&adj.to_be_bytes());
    }
    out
}

fn parse_cmap(d: &[u8], cmap: usize) -> Result<BTreeMap<u32, u16>, String> {
    let n = u16_at(d, cmap + 2) as usize;
    let mut subtables = Vec::new();
    for i in 0..n {
        let o = cmap + 4 + 8 * i;
        subtables.push((u16_at(d, o), u16_at(d, o + 2), cmap + u32_at(d, o + 4) as usize));
    }
    // PDFBox's TrueTypeFont.getUnicodeCmapLookup: Windows UCS-4, then Unicode full, Windows BMP, Unicode BMP.
    let order = [(3, 10), (0, 4), (0, 6), (3, 1), (0, 3), (0, 2), (0, 1), (0, 0)];
    for (pid, eid) in order {
        if let Some(&(_, _, off)) = subtables.iter().find(|(p, e, _)| *p == pid && *e == eid) {
            return parse_cmap_subtable(d, off);
        }
    }
    Err("font has no Unicode cmap".into())
}

fn parse_cmap_subtable(d: &[u8], o: usize) -> Result<BTreeMap<u32, u16>, String> {
    let mut map = BTreeMap::new();
    match u16_at(d, o) {
        4 => {
            let segx2 = u16_at(d, o + 6) as usize;
            let ends = o + 14;
            let starts = ends + segx2 + 2;
            let deltas = starts + segx2;
            let ranges = deltas + segx2;
            for s in 0..segx2 / 2 {
                let end = u16_at(d, ends + 2 * s) as u32;
                let start = u16_at(d, starts + 2 * s) as u32;
                let delta = u16_at(d, deltas + 2 * s);
                let ro = u16_at(d, ranges + 2 * s) as usize;
                if start == 0xFFFF {
                    continue;
                }
                for c in start..=end {
                    let g = if ro == 0 {
                        (c as u16).wrapping_add(delta)
                    } else {
                        let p = ranges + 2 * s + ro + 2 * (c - start) as usize;
                        let g = u16_at(d, p);
                        if g == 0 { 0 } else { g.wrapping_add(delta) }
                    };
                    if g != 0 {
                        map.insert(c, g);
                    }
                }
            }
        }
        12 => {
            let n = u32_at(d, o + 12) as usize;
            for i in 0..n {
                let p = o + 16 + 12 * i;
                let start = u32_at(d, p);
                let end = u32_at(d, p + 4);
                let g0 = u32_at(d, p + 8);
                for c in start..=end {
                    let g = g0 + (c - start);
                    if g != 0 && g <= 0xFFFF {
                        map.insert(c, g as u16);
                    }
                }
            }
        }
        f => return Err(format!("cmap format {f} is not supported")),
    }
    Ok(map)
}

fn parse_name(d: &[u8], name: Option<(usize, usize)>) -> Option<String> {
    let (o, _) = name?;
    let count = u16_at(d, o + 2) as usize;
    let strings = o + u16_at(d, o + 4) as usize;
    for i in 0..count {
        let r = o + 6 + 12 * i;
        let (pid, _eid, _lid, nid) = (u16_at(d, r), u16_at(d, r + 2), u16_at(d, r + 4), u16_at(d, r + 6));
        if nid != 6 {
            continue;
        }
        let len = u16_at(d, r + 8) as usize;
        let off = strings + u16_at(d, r + 10) as usize;
        let bytes = &d[off..off + len];
        let s = if pid == 3 || pid == 0 {
            let u: Vec<u16> = bytes.chunks(2).map(|c| u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)])).collect();
            String::from_utf16_lossy(&u)
        } else {
            bytes.iter().map(|&b| b as char).collect()
        };
        if !s.is_empty() {
            return Some(s);
        }
    }
    None
}
