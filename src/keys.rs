use alacritty_terminal::term::TermMode;
use gpui::{Keystroke, Modifiers};

pub fn encode(keystroke: &Keystroke, mode: TermMode) -> Option<Vec<u8>> {
    let mods = &keystroke.modifiers;
    let modifier_param = 1 + mods.shift as u8 + 2 * mods.alt as u8 + 4 * mods.control as u8;
    let has_modifiers = modifier_param > 1;
    let app_cursor = mode.contains(TermMode::APP_CURSOR);

    let cursor_key = |code: char| {
        if has_modifiers {
            format!("\x1b[1;{modifier_param}{code}")
        } else if app_cursor {
            format!("\x1bO{code}")
        } else {
            format!("\x1b[{code}")
        }
    };
    let function_key = |code: char| {
        if has_modifiers {
            format!("\x1b[1;{modifier_param}{code}")
        } else {
            format!("\x1bO{code}")
        }
    };
    let tilde_key = |number: u8| {
        if has_modifiers {
            format!("\x1b[{number};{modifier_param}~")
        } else {
            format!("\x1b[{number}~")
        }
    };

    let sequence = match keystroke.key.as_str() {
        "enter" if mods.alt => "\x1b\r".to_string(),
        "enter" => "\r".to_string(),
        "backspace" if mods.control => "\x08".to_string(),
        "backspace" if mods.alt => "\x1b\x7f".to_string(),
        "backspace" => "\x7f".to_string(),
        "tab" if mods.shift => "\x1b[Z".to_string(),
        "tab" => "\t".to_string(),
        "escape" => "\x1b".to_string(),
        "up" => cursor_key('A'),
        "down" => cursor_key('B'),
        "right" => cursor_key('C'),
        "left" => cursor_key('D'),
        "home" => cursor_key('H'),
        "end" => cursor_key('F'),
        "insert" => tilde_key(2),
        "delete" => tilde_key(3),
        "pageup" => tilde_key(5),
        "pagedown" => tilde_key(6),
        "f1" => function_key('P'),
        "f2" => function_key('Q'),
        "f3" => function_key('R'),
        "f4" => function_key('S'),
        "f5" => tilde_key(15),
        "f6" => tilde_key(17),
        "f7" => tilde_key(18),
        "f8" => tilde_key(19),
        "f9" => tilde_key(20),
        "f10" => tilde_key(21),
        "f11" => tilde_key(23),
        "f12" => tilde_key(24),
        key if mods.control => return control_byte(key).map(|byte| vec![byte]),
        "space" => " ".to_string(),
        _ => keystroke.key_char.clone()?,
    };
    Some(sequence.into_bytes())
}

pub fn arrow(up: bool, mode: TermMode) -> Vec<u8> {
    let code = if up { 'A' } else { 'B' };
    if mode.contains(TermMode::APP_CURSOR) {
        format!("\x1bO{code}").into_bytes()
    } else {
        format!("\x1b[{code}").into_bytes()
    }
}

pub const WHEEL_UP: u8 = 64;
pub const WHEEL_DOWN: u8 = 65;
pub const MOTION: u8 = 32;
pub const NO_BUTTON: u8 = 3;

pub fn mouse_report(
    button: u8,
    pressed: bool,
    modifiers: &Modifiers,
    column: usize,
    line: usize,
    mode: TermMode,
) -> Vec<u8> {
    let code =
        button + 4 * modifiers.shift as u8 + 8 * modifiers.alt as u8 + 16 * modifiers.control as u8;
    if mode.contains(TermMode::SGR_MOUSE) {
        let action = if pressed { 'M' } else { 'm' };
        format!("\x1b[<{code};{};{}{action}", column + 1, line + 1).into_bytes()
    } else {
        let code = if pressed { code } else { code | NO_BUTTON };
        let coordinate = |value: usize| (32 + 1 + value).min(255) as u8;
        vec![
            0x1b,
            b'[',
            b'M',
            32 + code,
            coordinate(column),
            coordinate(line),
        ]
    }
}

fn control_byte(key: &str) -> Option<u8> {
    let mut chars = key.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else {
        return (key == "space").then_some(0);
    };
    match c {
        'a'..='z' => Some(c as u8 - b'a' + 1),
        '@' | '2' => Some(0x00),
        '[' | '3' => Some(0x1b),
        '\\' | '4' => Some(0x1c),
        ']' | '5' => Some(0x1d),
        '^' | '6' => Some(0x1e),
        '_' | '-' | '7' => Some(0x1f),
        '/' => Some(0x1f),
        '8' | '?' => Some(0x7f),
        _ => None,
    }
}
