use super::palette::{ColorScheme, luminance, with_alpha};
use gpui::{Hsla, Rgba, rgb};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Appearance {
    Light,
    Dark,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct Theme {
    pub bg: Hsla,
    pub fg: Hsla,
    pub fg_muted: Hsla,
    pub fg_dim: Hsla,
    pub surface: Hsla,
    pub border: Hsla,
    pub hover: Hsla,
    pub accent: Hsla,
    pub accent_soft: Hsla,
    pub accent_foreground: Hsla,
    pub warning: Hsla,
    pub danger: Hsla,
    pub backdrop: Hsla,
    pub diff_add: Hsla,
    pub diff_remove: Hsla,
    pub diff_hunk: Hsla,
    pub diff: DiffColors,
    pub list_selected: Hsla,
    pub find_match: Hsla,
    pub find_match_text: Hsla,
    pub find_current: Hsla,
    pub find_current_text: Hsla,
    pub find_border: Hsla,
    pub syntax: SyntaxColors,
}

#[derive(Debug, Clone, Copy)]
pub struct DiffColors {
    pub added_line: Hsla,
    pub removed_line: Hsla,
    pub added_word: Hsla,
    pub removed_word: Hsla,
    pub hatch: Hsla,
    pub modified: Hsla,
    pub added: Hsla,
    pub removed: Hsla,
    pub renamed: Hsla,
}

#[derive(Debug, Clone, Copy)]
pub struct SyntaxColors {
    pub comment: Hsla,
    pub string: Hsla,
    pub constant: Hsla,
    pub keyword: Hsla,
    pub function: Hsla,
    pub type_name: Hsla,
    pub tag: Hsla,
    pub attribute: Hsla,
    pub variable: Hsla,
}

const FALLBACK_BACKGROUND: u32 = 0x19_17_1f;
const FALLBACK_FOREGROUND: u32 = 0xc9_c2_d9;
const FALLBACK_ACCENT: u32 = 0xc3_70_d3;

impl Theme {
    pub fn from_scheme(theme: &ColorScheme) -> Self {
        let bg = theme.background.unwrap_or(rgb(FALLBACK_BACKGROUND));
        let fg = theme.foreground.unwrap_or(rgb(FALLBACK_FOREGROUND));
        let accent = theme.palette_color(4).unwrap_or(rgb(FALLBACK_ACCENT));
        let warning = theme.palette_color(3).unwrap_or(rgb(0xe0_af_68));
        let danger = theme.palette_color(1).unwrap_or(rgb(0xec_48_99));
        let diff_add = theme.palette_color(2).unwrap_or(rgb(0x22_c5_5e));
        let diff_hunk = theme.palette_color(6).unwrap_or(accent);
        let renamed = [diff_hunk, accent, theme.palette_color(5).unwrap_or(accent)]
            .into_iter()
            .find(|color| {
                [diff_add, danger, warning]
                    .iter()
                    .all(|other| hue_gap((*color).into(), (*other).into()) >= 0.06)
            })
            .unwrap_or(diff_hunk);
        let light = Hsla::from(bg).l > 0.5;
        let over = |color: Rgba, alpha: f32, under: Hsla| {
            let mut alpha = alpha;
            while alpha > 0.06
                && contrast(fg.into(), blend(with_alpha(color, alpha).into(), under)) < 4.5
            {
                alpha -= 0.02;
            }
            blend(with_alpha(color, alpha).into(), under)
        };
        let added_line = over(diff_add, 0.13, bg.into());
        let removed_line = over(danger, 0.13, bg.into());
        let code_backgrounds = [
            bg.into(),
            added_line,
            removed_line,
            over(diff_add, 0.28, added_line),
            over(danger, 0.28, removed_line),
        ];
        let code = |color: Hsla| readable(color, &code_backgrounds);
        let on_bg =
            [warning, diff_add, danger, renamed].map(|color| readable(color.into(), &[bg.into()]));
        let fill = |alpha: f32| blend(with_alpha(accent, alpha).into(), bg.into());
        let mut alpha = if light { 0.16 } else { 0.24 };
        while alpha > 0.06
            && on_bg
                .iter()
                .map(|color| readable(*color, &[bg.into(), fill(alpha)]))
                .chain([fg.into()])
                .any(|color| contrast(color, fill(alpha)) < 4.5 || contrast(color, bg.into()) < 4.5)
        {
            alpha -= 0.02;
        }
        let list_selected = fill(alpha);
        let raised = blend(with_alpha(fg, 0.08).into(), bg.into());
        let listed = |color: Rgba| readable(color.into(), &[bg.into(), list_selected, raised]);

        let mut theme = Self {
            bg: bg.into(),
            fg: fg.into(),
            fg_muted: with_alpha(fg, 0.65).into(),
            fg_dim: with_alpha(fg, 0.4).into(),
            surface: with_alpha(fg, 0.08).into(),
            border: blend(with_alpha(fg, 0.12).into(), bg.into()),
            hover: with_alpha(fg, 0.06).into(),
            accent: accent.into(),
            accent_soft: with_alpha(accent, 0.1).into(),
            accent_foreground: contrasting_foreground(accent).into(),
            warning: warning.into(),
            danger: danger.into(),
            backdrop: gpui::hsla(0.0, 0.0, 0.0, 0.3),
            diff_add: diff_add.into(),
            diff_remove: danger.into(),
            diff_hunk: diff_hunk.into(),
            diff: DiffColors {
                added_line,
                removed_line,
                added_word: code_backgrounds[3],
                removed_word: code_backgrounds[4],
                hatch: with_alpha(fg, if light { 0.22 } else { 0.32 }).into(),
                modified: listed(warning),
                added: listed(diff_add),
                removed: listed(danger),
                renamed: listed(renamed),
            },
            list_selected,
            find_match: with_alpha(warning, 0.4).into(),
            find_match_text: fg.into(),
            find_current: warning.into(),
            find_current_text: fg.into(),
            find_border: readable(warning.into(), &[bg.into(), added_line, removed_line]),
            syntax: SyntaxColors {
                comment: code(blend(with_alpha(fg, 0.55).into(), bg.into())),
                string: code(diff_add.into()),
                constant: code(warning.into()),
                keyword: code(theme.palette_color(5).unwrap_or(accent).into()),
                function: code(accent.into()),
                type_name: code(diff_hunk.into()),
                tag: code(danger.into()),
                attribute: code(theme.palette_color(11).unwrap_or(warning).into()),
                variable: code(theme.palette_color(14).unwrap_or(diff_hunk).into()),
            },
        };
        (theme.find_match, theme.find_match_text) = find_match(&theme, warning, light);
        (theme.find_current, theme.find_current_text) = find_current(warning.into(), light);
        theme
    }

    pub fn raised(&self) -> Hsla {
        blend(self.surface, self.bg)
    }

    pub fn sunken(&self) -> Hsla {
        let alpha = if self.bg.l > 0.5 { 0.03 } else { 0.1 };
        blend(gpui::hsla(0.0, 0.0, 0.0, alpha), self.bg)
    }

    pub fn border_solid(&self) -> Hsla {
        self.border
    }

    pub fn fg_alpha(&self, alpha: f32) -> Hsla {
        let mut color = self.fg;
        color.a = alpha;
        color
    }
}

fn blend(top: Hsla, bottom: Hsla) -> Hsla {
    let top: Rgba = top.into();
    let bottom: Rgba = bottom.into();
    let mix = |top_channel: f32, bottom_channel: f32| {
        top_channel * top.a + bottom_channel * (1.0 - top.a)
    };
    Rgba {
        r: mix(top.r, bottom.r),
        g: mix(top.g, bottom.g),
        b: mix(top.b, bottom.b),
        a: 1.0,
    }
    .into()
}

fn find_match(theme: &Theme, warning: Rgba, light: bool) -> (Hsla, Hsla) {
    let mut alpha = if light { 0.0 } else { 0.4 };
    loop {
        let fill: Hsla = with_alpha(warning, alpha).into();
        let shown = [theme.bg, theme.diff.added_line, theme.diff.removed_line]
            .map(|under| blend(fill, under));
        let text = readable(theme.fg, &shown);
        if alpha <= 0.1 || shown.iter().all(|shown| contrast(text, *shown) >= 4.5) {
            return (fill, text);
        }
        alpha -= 0.02;
    }
}

fn find_current(warning: Hsla, light: bool) -> (Hsla, Hsla) {
    let text = gpui::hsla(0.0, 0.0, 0.0, 1.0);
    let mut fill = warning;
    if light {
        fill.s = fill.s.max(0.9);
        fill.l = 0.4;
    }
    while contrast(text, fill) < 7.0 && fill.l < 0.99 {
        fill.l += 0.01;
    }
    (fill, text)
}

fn hue_gap(left: Hsla, right: Hsla) -> f32 {
    let gap = (left.h - right.h).abs();
    gap.min(1.0 - gap)
}

fn relative_luminance(color: Hsla) -> f32 {
    let color: Rgba = color.into();
    let linear = |channel: f32| {
        if channel <= 0.040_45 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
}

fn contrast(color: Hsla, background: Hsla) -> f32 {
    let (a, b) = (relative_luminance(color), relative_luminance(background));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn readable(color: Hsla, backgrounds: &[Hsla]) -> Hsla {
    let worst = |shown: Hsla| {
        backgrounds
            .iter()
            .map(|background| contrast(shown, *background))
            .fold(f32::MAX, f32::min)
    };
    let toward = if backgrounds[0].l > 0.5 { -0.01 } else { 0.01 };
    let mut best = color;
    for step in [toward, -toward] {
        let mut shown = color;
        while worst(shown) < 4.5 && (0.0..=1.0).contains(&(shown.l + step)) {
            shown.l += step;
        }
        if worst(shown) >= 4.5 {
            return shown;
        }
        if worst(shown) > worst(best) {
            best = shown;
        }
    }
    best
}

pub fn contrasting_foreground(color: Rgba) -> Rgba {
    if luminance(color) > 0.6 {
        rgb(0x00_00_00)
    } else {
        rgb(0xff_ff_ff)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn themes() -> [Theme; 3] {
        [
            (0x19_17_1f, 0xc9_c2_d9),
            (0xff_ff_ff, 0x1a_1a_1a),
            (0xfa_f9_f5, 0x3d_39_29),
        ]
        .map(|(background, foreground)| {
            Theme::from_scheme(&ColorScheme {
                background: Some(rgb(background)),
                foreground: Some(rgb(foreground)),
                ..ColorScheme::default()
            })
        })
    }

    #[test]
    fn every_bundled_theme_keeps_code_and_file_status_colors_readable_and_coloured() {
        for (name, source) in crate::assets::Assets::themes() {
            let theme = Theme::from_scheme(&ColorScheme::parse(source));
            let (syntax, diff) = (theme.syntax, theme.diff);
            let colored = [
                syntax.string,
                syntax.constant,
                syntax.keyword,
                syntax.function,
                syntax.type_name,
                syntax.tag,
                syntax.attribute,
                syntax.variable,
            ];
            let code_backgrounds = [
                theme.bg,
                diff.added_line,
                diff.removed_line,
                diff.added_word,
                diff.removed_word,
            ];
            for color in colored.iter().chain([&syntax.comment]) {
                for background in code_backgrounds {
                    let ratio = contrast(*color, background);
                    assert!(
                        ratio >= 4.5,
                        "{name}: {color:?} on {background:?} has contrast {ratio}"
                    );
                }
            }
            for under in [theme.bg, diff.added_line, diff.removed_line] {
                let found = blend(theme.find_match, under);
                let ratio = contrast(theme.find_match_text, found);
                assert!(
                    ratio >= 4.5,
                    "{name}: a find match over {under:?} has contrast {ratio}"
                );
            }
            let current = contrast(theme.find_current_text, theme.find_current);
            assert!(
                current >= 4.5,
                "{name}: the current find match has contrast {current}"
            );
            let apart = contrast(theme.find_current, blend(theme.find_match, theme.bg));
            assert!(
                theme.find_match.a == 0.0 || apart >= 1.5,
                "{name}: the current find match is {apart} apart from the others"
            );
            for under in [theme.bg, diff.added_line, diff.removed_line] {
                let ratio = contrast(theme.find_border, under);
                assert!(
                    ratio >= 3.0,
                    "{name}: a find match outline over {under:?} has contrast {ratio}"
                );
            }
            let field = contrast(diff.removed, theme.raised());
            assert!(
                field >= 3.0,
                "{name}: a find field with no results has a border contrast of {field}"
            );
            let label = contrast(diff.removed, theme.raised());
            assert!(
                label >= 4.5,
                "{name}: the find widget's no-results label has contrast {label}"
            );
            for status in [diff.modified, diff.added, diff.removed, diff.renamed] {
                for background in [theme.bg, theme.list_selected] {
                    let ratio = contrast(status, background);
                    assert!(
                        ratio >= 4.5,
                        "{name}: {status:?} on {background:?} has contrast {ratio}"
                    );
                }
            }
            if ["Dark Modern", "Brogrammer", "Atom One Light"].contains(&name) {
                for color in colored {
                    assert!(color.s >= 0.4, "{name}: {color:?} lost its hue");
                }
                let statuses = [diff.modified, diff.added, diff.removed, diff.renamed];
                for (index, status) in statuses.iter().enumerate() {
                    for other in &statuses[index + 1..] {
                        let gap = hue_gap(*status, *other);
                        assert!(gap >= 0.05, "{name}: {status:?} and {other:?} share a hue");
                    }
                }
            }
        }
    }

    #[test]
    fn a_sunken_panel_is_darker_than_the_content() {
        for theme in themes() {
            assert!(theme.sunken().l < theme.bg.l);
        }
    }

    #[test]
    fn a_sunken_panel_stands_apart_from_an_active_tab_and_its_borders() {
        for theme in themes() {
            let sunken = theme.sunken().l;
            let from_tab = (sunken - theme.raised().l).abs();
            let from_border = (sunken - theme.border.l).abs();
            assert!(from_tab > 0.02, "only {from_tab} from an active tab");
            assert!(from_border > 0.04, "only {from_border} from a border");
        }
    }
}
