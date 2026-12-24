//! The chart's colours, 0xRRGGBB. The values are design/tokens.json. Direction
//! is never told by colour alone: arrows, signs and words stay.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Palette {
    #[default]
    Standard,
    ColourBlind,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Colours {
    pub background: u32,
    pub surface: u32,
    pub raised: u32,
    pub outline: u32,
    pub text: u32,
    pub muted: u32,
    pub axis: u32,
    pub up: u32,
    pub down: u32,
    pub on_direction: u32,
    pub last: u32,
    pub level: u32,
}

pub fn colours(dark: bool, palette: Palette) -> Colours {
    let (up, down) = match (palette, dark) {
        (Palette::Standard, true) => (0x3FBF7F, 0xEC635E),
        (Palette::Standard, false) => (0x087C59, 0xB93838),
        (Palette::ColourBlind, true) => (0x4C92F2, 0xF0902F),
        (Palette::ColourBlind, false) => (0x1D5FC1, 0xA84B00),
    };
    let pick = |d, l| if dark { d } else { l };
    Colours {
        background: pick(0x0B0F14, 0xFAFBFC),
        surface: pick(0x121820, 0xFFFFFF),
        raised: pick(0x1A222C, 0xF1F4F7),
        outline: pick(0x22303D, 0xD5DAE1),
        text: pick(0xE8ECF1, 0x10151B),
        muted: pick(0x8A97A8, 0x5C6673),
        axis: pick(0xA8B2C1, 0x55606F),
        up,
        down,
        on_direction: pick(0x0B0F14, 0xFFFFFF),
        last: 0xE0B25C,
        level: 0x3B82F6,
    }
}

/// Lines drawn over the candles, told apart by hue and by their names on the chart.
pub const LINES: [u32; 8] = [
    0xE0B25C, 0x5AB0F6, 0xC58AF9, 0x4FC3C7, 0xF28CB1, 0xA3C55B, 0xF29D52, 0x9AA7F0,
];

pub fn is_colour(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn parse(s: &str) -> Option<u32> {
    is_colour(s)
        .then(|| u32::from_str_radix(&s[1..], 16).ok())
        .flatten()
}

pub fn rgb(c: u32) -> (f64, f64, f64) {
    let part = |shift: u32| f64::from((c >> shift) & 0xFF) / 255.0;
    (part(16), part(8), part(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(c: u32) -> f64 {
        let (r, g, b) = rgb(c);
        let f = |v: f64| {
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b)
    }

    #[test]
    fn words_on_buy_and_sell_buttons_can_be_read() {
        for dark in [true, false] {
            for p in [Palette::Standard, Palette::ColourBlind] {
                let c = colours(dark, p);
                for (a, b) in [
                    (c.up, c.on_direction),
                    (c.down, c.on_direction),
                    (c.text, c.background),
                    (c.muted, c.background),
                ] {
                    let (x, y) = (luminance(a), luminance(b));
                    let ratio = (x.max(y) + 0.05) / (x.min(y) + 0.05);
                    assert!(ratio >= 4.5, "{a:06X} on {b:06X} is {ratio:.2}");
                }
            }
        }
    }

    #[test]
    fn reads_a_colour() {
        assert_eq!(parse("#38bdf8"), Some(0x38BDF8));
        assert_eq!(parse("38bdf8"), None);
        assert_eq!(parse("#38bdfé"), None);
    }
}
