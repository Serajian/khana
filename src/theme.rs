//! The eight colour themes.
// Colors are written as RRGGBB_AA.
#![allow(clippy::unusual_byte_groupings)]

use gpui::Rgba;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeId {
    #[default]
    Khana,
    Dusk,
    Paper,
    Sage,
    Dark,
    Midnight,
    Nord,
    Light,
}

impl ThemeId {
    pub const ALL: [ThemeId; 8] = [
        ThemeId::Khana,
        ThemeId::Dusk,
        ThemeId::Paper,
        ThemeId::Sage,
        ThemeId::Dark,
        ThemeId::Midnight,
        ThemeId::Nord,
        ThemeId::Light,
    ];

    pub fn theme(self) -> &'static Theme {
        &THEMES[self as usize]
    }
}

pub struct Theme {
    pub name: &'static str,
    pub bg: Rgba,
    pub panel: Rgba,
    /// Menus, popups and the palette.
    pub raised: Rgba,
    /// The top bar, the rail and the status bar.
    pub chrome: Rgba,
    pub border: Rgba,
    /// Background of what is selected.
    pub sel: Rgba,
    pub tab: Rgba,
    /// Covers the window behind the palette.
    pub scrim: Rgba,
    pub text: Rgba,
    pub strong: Rgba,
    pub muted: Rgba,
    /// Line numbers.
    pub faint: Rgba,
    pub keyword: Rgba,
    pub string: Rgba,
    pub function: Rgba,
    pub kind: Rgba,
    pub comment: Rgba,
    pub added: Rgba,
    pub removed: Rgba,
    pub modified: Rgba,
    pub added_line: Rgba,
    pub removed_line: Rgba,
    pub added_word: Rgba,
    pub removed_word: Rgba,
    /// Plain text on a removed line.
    pub removed_text: Rgba,
    pub accent: Rgba,
    pub on_accent: Rgba,
    pub on_modified: Rgba,
}

const fn rgba(hex: u32) -> Rgba {
    let [r, g, b, a] = hex.to_be_bytes();
    Rgba { r: r as f32 / 255., g: g as f32 / 255., b: b as f32 / 255., a: a as f32 / 255. }
}

static THEMES: [Theme; 8] = [
    Theme {
        name: "Khana",
        bg: rgba(0x1C1916_FF),
        panel: rgba(0x221E1A_FF),
        raised: rgba(0x2B2621_FF),
        chrome: rgba(0x14110D_FF),
        border: rgba(0x40382F_FF),
        sel: rgba(0x352D25_FF),
        tab: rgba(0x2B2621_FF),
        scrim: rgba(0x0A0806_8C),
        text: rgba(0xE6DDCE_FF),
        strong: rgba(0xF2EBE1_FF),
        muted: rgba(0xC6BBA8_FF),
        faint: rgba(0xB8AD9A_FF),
        keyword: rgba(0xFEC7A8_FF),
        string: rgba(0xBEDC99_FF),
        function: rgba(0x9DDAFE_FF),
        kind: rgba(0xEBD084_FF),
        comment: rgba(0xC1B49D_FF),
        added: rgba(0x83EEE7_FF),
        removed: rgba(0xFFA6A8_FF),
        modified: rgba(0xF8BD77_FF),
        added_line: rgba(0x2FA6A6_24),
        removed_line: rgba(0xE0566A_26),
        added_word: rgba(0x2FA6A6_57),
        removed_word: rgba(0xE0566A_59),
        removed_text: rgba(0xEBCFCF_FF),
        accent: rgba(0xF0705A_FF),
        on_accent: rgba(0x14110D_FF),
        on_modified: rgba(0x14110D_FF),
    },
    Theme {
        name: "Dusk",
        bg: rgba(0x262829_FF),
        panel: rgba(0x2C2E30_FF),
        raised: rgba(0x36393B_FF),
        chrome: rgba(0x1F2122_FF),
        border: rgba(0x4A4E51_FF),
        sel: rgba(0x3D4348_FF),
        tab: rgba(0x36393B_FF),
        scrim: rgba(0x101213_8C),
        text: rgba(0xDDE2E5_FF),
        strong: rgba(0xEDF0F2_FF),
        muted: rgba(0xBBC1C4_FF),
        faint: rgba(0xADB3B6_FF),
        keyword: rgba(0xDCD0F7_FF),
        string: rgba(0xBDDEC3_FF),
        function: rgba(0xB5DBF6_FF),
        kind: rgba(0xE5D4B1_FF),
        comment: rgba(0xB3BABE_FF),
        added: rgba(0xC0E4FF_FF),
        removed: rgba(0xF1B584_FF),
        modified: rgba(0xE1C3DE_FF),
        added_line: rgba(0x4C9BD6_26),
        removed_line: rgba(0xD98A3D_26),
        added_word: rgba(0x4C9BD6_61),
        removed_word: rgba(0xD98A3D_61),
        removed_text: rgba(0xDDD8D4_FF),
        accent: rgba(0x8DBCE0_FF),
        on_accent: rgba(0x1F2122_FF),
        on_modified: rgba(0x1F2122_FF),
    },
    Theme {
        name: "Paper",
        bg: rgba(0xFAF5E9_FF),
        panel: rgba(0xF3EDDE_FF),
        raised: rgba(0xFFFBF1_FF),
        chrome: rgba(0xEAE2D0_FF),
        border: rgba(0xD5CBB5_FF),
        sel: rgba(0xE9DDC3_FF),
        tab: rgba(0xFAF5E9_FF),
        scrim: rgba(0x322A1E_4C),
        text: rgba(0x312A22_FF),
        strong: rgba(0x1A1510_FF),
        muted: rgba(0x655B4F_FF),
        faint: rgba(0x696053_FF),
        keyword: rgba(0x8B2E22_FF),
        string: rgba(0x315928_FF),
        function: rgba(0x125189_FF),
        kind: rgba(0x6D4803_FF),
        comment: rgba(0x645849_FF),
        added: rgba(0x035E5F_FF),
        removed: rgba(0x7A0220_FF),
        modified: rgba(0x874901_FF),
        added_line: rgba(0x1A8C96_21),
        removed_line: rgba(0xD0405A_1C),
        added_word: rgba(0x1A8C96_4A),
        removed_word: rgba(0xD0405A_45),
        removed_text: rgba(0x635051_FF),
        accent: rgba(0xB3321F_FF),
        on_accent: rgba(0xFFFBF1_FF),
        on_modified: rgba(0xFFFBF1_FF),
    },
    Theme {
        name: "Sage",
        bg: rgba(0xE6F1E3_FF),
        panel: rgba(0xDDEAD9_FF),
        raised: rgba(0xF0F7EE_FF),
        chrome: rgba(0xD2E1CE_FF),
        border: rgba(0xB7CBB2_FF),
        sel: rgba(0xC9DEC6_FF),
        tab: rgba(0xE6F1E3_FF),
        scrim: rgba(0x1C2A1E_4C),
        text: rgba(0x272F28_FF),
        strong: rgba(0x161B17_FF),
        muted: rgba(0x48554A_FF),
        faint: rgba(0x4D594F_FF),
        keyword: rgba(0x52347E_FF),
        string: rgba(0x144E26_FF),
        function: rgba(0x00447A_FF),
        kind: rgba(0x643A03_FF),
        comment: rgba(0x445346_FF),
        added: rgba(0x014A83_FF),
        removed: rgba(0x562401_FF),
        modified: rgba(0x753671_FF),
        added_line: rgba(0x2B78C5_21),
        removed_line: rgba(0xC8641B_21),
        added_word: rgba(0x2B78C5_47),
        removed_word: rgba(0xC8641B_47),
        removed_text: rgba(0x56473F_FF),
        accent: rgba(0x1F6650_FF),
        on_accent: rgba(0xF0F7EE_FF),
        on_modified: rgba(0xF0F7EE_FF),
    },
    Theme {
        name: "Dark",
        bg: rgba(0x0F1115_FF),
        panel: rgba(0x13161C_FF),
        raised: rgba(0x1A1E26_FF),
        chrome: rgba(0x0B0D11_FF),
        border: rgba(0x2A303B_FF),
        sel: rgba(0x1F2633_FF),
        tab: rgba(0x1A1E26_FF),
        scrim: rgba(0x000000_73),
        text: rgba(0xD7DAE0_FF),
        strong: rgba(0xF3F5F8_FF),
        muted: rgba(0x9AA3B2_FF),
        faint: rgba(0x8A93A3_FF),
        keyword: rgba(0xC792EA_FF),
        string: rgba(0xA5D6A7_FF),
        function: rgba(0x82AAFF_FF),
        kind: rgba(0xFFCB6B_FF),
        comment: rgba(0x8F98A8_FF),
        added: rgba(0x84EDDF_FF),
        removed: rgba(0xFE9A92_FF),
        modified: rgba(0xF0A35E_FF),
        added_line: rgba(0x2FA6A6_24),
        removed_line: rgba(0xE0566A_26),
        added_word: rgba(0x2FA6A6_5C),
        removed_word: rgba(0xE0566A_5C),
        removed_text: rgba(0xDCC4C4_FF),
        accent: rgba(0x5B9BFF_FF),
        on_accent: rgba(0x0B0D11_FF),
        on_modified: rgba(0x0B0D11_FF),
    },
    Theme {
        name: "Midnight",
        bg: rgba(0x0B1020_FF),
        panel: rgba(0x0F1528_FF),
        raised: rgba(0x161E38_FF),
        chrome: rgba(0x080C18_FF),
        border: rgba(0x25305A_FF),
        sel: rgba(0x1A2442_FF),
        tab: rgba(0x141B33_FF),
        scrim: rgba(0x000000_80),
        text: rgba(0xDCE3F2_FF),
        strong: rgba(0xF4F7FD_FF),
        muted: rgba(0x97A2C0_FF),
        faint: rgba(0x8A95B5_FF),
        keyword: rgba(0xFF8FC0_FF),
        string: rgba(0x7EE0B5_FF),
        function: rgba(0x7CBEFF_FF),
        kind: rgba(0xFFD580_FF),
        comment: rgba(0x919CBB_FF),
        added: rgba(0x7EE0B5_FF),
        removed: rgba(0xFF8F9F_FF),
        modified: rgba(0xFFB86B_FF),
        added_line: rgba(0x7EE0B5_1C),
        removed_line: rgba(0xFF7A8C_21),
        added_word: rgba(0x7EE0B5_45),
        removed_word: rgba(0xFF7A8C_57),
        removed_text: rgba(0xDDC6D0_FF),
        accent: rgba(0x6CB6FF_FF),
        on_accent: rgba(0x080C18_FF),
        on_modified: rgba(0x080C18_FF),
    },
    Theme {
        name: "Nord",
        bg: rgba(0x2E3440_FF),
        panel: rgba(0x343A47_FF),
        raised: rgba(0x3B4252_FF),
        chrome: rgba(0x272C36_FF),
        border: rgba(0x4C566A_FF),
        sel: rgba(0x434C5E_FF),
        tab: rgba(0x3B4252_FF),
        scrim: rgba(0x14181E_8C),
        text: rgba(0xE5E9F0_FF),
        strong: rgba(0xF4F6FA_FF),
        muted: rgba(0xC0C8D4_FF),
        faint: rgba(0xBCC4D0_FF),
        keyword: rgba(0xDDBBD7_FF),
        string: rgba(0xBBD6A5_FF),
        function: rgba(0xA3D3E0_FF),
        kind: rgba(0xEFD49C_FF),
        comment: rgba(0xBFC7D3_FF),
        added: rgba(0xB9D3A3_FF),
        removed: rgba(0xF0B4B9_FF),
        modified: rgba(0xEBB08F_FF),
        added_line: rgba(0xA3BE8C_26),
        removed_line: rgba(0xBF616A_38),
        added_word: rgba(0xA3BE8C_4C),
        removed_word: rgba(0xBF616A_75),
        removed_text: rgba(0xEBDADC_FF),
        accent: rgba(0x8FC8D8_FF),
        on_accent: rgba(0x232831_FF),
        on_modified: rgba(0x232831_FF),
    },
    Theme {
        name: "Light",
        bg: rgba(0xFFFFFF_FF),
        panel: rgba(0xF6F7F9_FF),
        raised: rgba(0xFFFFFF_FF),
        chrome: rgba(0xECEEF2_FF),
        border: rgba(0xD3D8DF_FF),
        sel: rgba(0xDDE8F8_FF),
        tab: rgba(0xFFFFFF_FF),
        scrim: rgba(0x141920_47),
        text: rgba(0x24292F_FF),
        strong: rgba(0x11151A_FF),
        muted: rgba(0x525B66_FF),
        faint: rgba(0x59626D_FF),
        keyword: rgba(0x6B3CC4_FF),
        string: rgba(0x0B5222_FF),
        function: rgba(0x0A4A9E_FF),
        kind: rgba(0x7F3000_FF),
        comment: rgba(0x525B66_FF),
        added: rgba(0x14652B_FF),
        removed: rgba(0xB31D28_FF),
        modified: rgba(0x9C4000_FF),
        added_line: rgba(0x1A7F37_1A),
        removed_line: rgba(0xCF222E_14),
        added_word: rgba(0x1A7F37_3D),
        removed_word: rgba(0xCF222E_36),
        removed_text: rgba(0x5E3337_FF),
        accent: rgba(0x0860C4_FF),
        on_accent: rgba(0xFFFFFF_FF),
        on_modified: rgba(0xFFFFFF_FF),
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    fn over(top: Rgba, under: Rgba) -> Rgba {
        let mix = |a: f32, b: f32| a * top.a + b * (1. - top.a);
        Rgba { r: mix(top.r, under.r), g: mix(top.g, under.g), b: mix(top.b, under.b), a: 1. }
    }

    fn contrast(a: Rgba, b: Rgba) -> f32 {
        let linear = |c: f32| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
        let light = |c: Rgba| 0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b);
        let (a, b) = (light(a), light(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn every_theme_keeps_its_place_and_name() {
        let names: Vec<_> = ThemeId::ALL.iter().map(|id| id.theme().name).collect();
        assert_eq!(names, ["Khana", "Dusk", "Paper", "Sage", "Dark", "Midnight", "Nord", "Light"]);
    }

    #[test]
    fn code_is_readable_on_every_kind_of_line() {
        for theme in ThemeId::ALL.map(ThemeId::theme) {
            let lines = [
                theme.bg,
                over(theme.added_line, theme.bg),
                over(theme.removed_line, theme.bg),
                over(theme.added_word, over(theme.added_line, theme.bg)),
                over(theme.removed_word, over(theme.removed_line, theme.bg)),
            ];
            for (index, line) in lines.into_iter().enumerate() {
                for ink in [theme.strong, theme.keyword, theme.string, theme.function, theme.kind] {
                    let found = contrast(ink, line);
                    assert!(found >= 3., "{}: contrast {found} on line kind {index}", theme.name);
                }
            }
            assert!(contrast(theme.text, theme.bg) >= 7., "{}", theme.name);
            assert!(contrast(theme.faint, theme.bg) >= 4.5, "{}", theme.name);
        }
    }
}
