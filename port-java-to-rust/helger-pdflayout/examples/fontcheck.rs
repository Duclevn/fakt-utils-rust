use helger_pdflayout::font::LoadedFont;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let data: &'static [u8] = Box::leak(std::fs::read(&a[1]).unwrap().into_boxed_slice());
    let f = LoadedFont::parse(data, '?').unwrap();
    let probe = std::fs::read_to_string(&a[2]).unwrap();
    let mut bad = 0;
    for (i, line) in probe.lines().enumerate() {
        let p: Vec<&str> = line.split(' ').collect();
        if i == 0 {
            println!("H {} D {} (java {} {})", f.text_height(1000.0), f.descent(1000.0), p[1], p[3]);
            continue;
        }
        let cp = u32::from_str_radix(p[0], 16).unwrap();
        let jw: f32 = p[1].parse().unwrap();
        let Some(c) = char::from_u32(cp) else { continue };
        let rw = f.string_width(&c.to_string(), 1000.0);
        if rw != jw {
            bad += 1;
            if bad < 10 {
                println!("{:x} java {} rust {}", cp, jw, rw);
            }
        }
    }
    println!("mismatches {bad}");
}
