use alacritty_terminal::{
    term::color::Colors,
    vte::ansi::{Color, NamedColor, Rgb},
};

const ANSI: [Rgb; 16] = [
    rgb(0x0d0c0c),
    rgb(0xc4746e),
    rgb(0x8a9a7b),
    rgb(0xc4b28a),
    rgb(0x8ba4b0),
    rgb(0xa292a3),
    rgb(0x8ea4a2),
    rgb(0xc8c093),
    rgb(0xa6a69c),
    rgb(0xe46876),
    rgb(0x87a987),
    rgb(0xe6c384),
    rgb(0x7fb4ca),
    rgb(0x938aa9),
    rgb(0x7aa89f),
    rgb(0xc5c9c5),
];

pub const FOREGROUND: Rgb = rgb(0xc5c9c5);
pub const BACKGROUND: Rgb = rgb(0x181616);
pub const CURSOR: Rgb = rgb(0xc8c093);
pub const SELECTION: Rgb = rgb(0x2d4f67);

const fn rgb(hex: u32) -> Rgb {
    Rgb {
        r: (hex >> 16) as u8,
        g: (hex >> 8) as u8,
        b: hex as u8,
    }
}

pub fn resolve(color: Color, colors: &Colors) -> Rgb {
    match color {
        Color::Spec(rgb) => rgb,
        Color::Named(name) => colors[name].unwrap_or_else(|| default_color(name as usize)),
        Color::Indexed(index) => {
            colors[index as usize].unwrap_or_else(|| default_color(index as usize))
        }
    }
}

pub fn default_color(index: usize) -> Rgb {
    match index {
        0..16 => ANSI[index],
        16..232 => {
            let cube = index - 16;
            let level = |value: usize| {
                if value == 0 {
                    0
                } else {
                    (value * 40 + 55) as u8
                }
            };
            Rgb {
                r: level(cube / 36),
                g: level(cube / 6 % 6),
                b: level(cube % 6),
            }
        }
        232..256 => {
            let gray = ((index - 232) * 10 + 8) as u8;
            Rgb {
                r: gray,
                g: gray,
                b: gray,
            }
        }
        _ if index == NamedColor::Background as usize => BACKGROUND,
        _ if index == NamedColor::Cursor as usize => CURSOR,
        _ => FOREGROUND,
    }
}

pub mod ui {
    pub const BORDER: u32 = 0x3a3a3a;
    pub const TEXT: u32 = 0xe0e0e0;
    pub const DIM_TEXT: u32 = 0x8a8a8a;
    pub const FAINT_TEXT: u32 = 0x6a6a6a;
    pub const TAB_BAR_BACKGROUND: u32 = 0x111111;
    pub const ACTIVE_TAB_BACKGROUND: u32 = 0x181818;
    pub const PANEL_BACKGROUND: u32 = 0x1c1c1c;
    pub const SELECTED_BACKGROUND: u32 = 0x2c2c2c;
}
