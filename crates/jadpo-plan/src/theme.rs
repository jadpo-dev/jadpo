//! The shades an application's pages are drawn with (area 22, "Your brand
//! colour"; chunk PG6c), worked out from its one brand colour as the program
//! is planned, so every host sends the same ones.
//!
//! They are worked out in OKLCH, where a step in lightness looks the same
//! size in any colour. A brand is used as it is wherever it can be read, and
//! made darker or lighter, keeping its hue, only until it can.

use std::collections::BTreeSet;

use jadpo_check::theme::{Motion, Theme};
use jadpo_std::pages::LOOK_SIZES;

/// White and black text, as `look.css` has them.
const ON_DARK: Shade = [255, 255, 255];
const ON_LIGHT: Shade = [0x17, 0x17, 0x17];

/// The page behind them, light and dark, as `look.css` has it.
const PAGE: Shade = [255, 255, 255];
const PAGE_DARK: Shade = [0x12, 0x12, 0x12];

/// The least contrast text may have, a little over WCAG AA's 4.5.
const READABLE: f64 = 4.6;

type Shade = [u8; 3];

/// What is sent after Jadpo's look: the brand's shades, then, for an app
/// with CSS of its own, every colour and size it may name and that CSS. It is
/// in no CSS layer, so it wins over the look's own.
///
/// `icons` are those of the links on every page, and `moves` what the app's
/// components ask for: `--share`, and movements.
pub(crate) fn look(
    theme: &Theme,
    css: Option<&str>,
    icons: &[(String, String)],
    moves: &(bool, BTreeSet<String>),
) -> Option<String> {
    let asked = asked(theme, icons, moves);
    let brand = theme.brand.map(styles);
    let Some(css) = css else {
        let all = brand.unwrap_or_default() + &asked;
        return (!all.is_empty()).then_some(all);
    };
    let (mut light, mut dark) = (String::new(), String::new());
    for (name, on_light, on_dark) in &theme.colours {
        light.push_str(&format!("--{name}:{};", hex(*on_light)));
        dark.push_str(&format!("--{name}:{};", hex(*on_dark)));
    }
    // `--corner` is the look's own already.
    let sizes = LOOK_SIZES
        .iter()
        .filter(|(name, _)| *name != "corner")
        .copied();
    let own = theme
        .sizes
        .iter()
        .map(|(name, size)| (name.as_str(), *size));
    for (name, size) in sizes.chain(own) {
        light.push_str(&format!("--{name}:{}rem;", f64::from(size) / 16.0));
    }
    let mut out = brand.unwrap_or_default();
    out.push_str(&format!(":root{{{light}}}"));
    if !dark.is_empty() {
        out.push_str(&format!(
            "@media(prefers-color-scheme:dark){{:root{{{dark}}}}}"
        ));
    }
    out.push_str(&asked);
    out.push_str(css);
    // Whoever asks for less motion has none of an app's own fades either.
    if css.contains("@view-transition") {
        out.push_str("@media(prefers-reduced-motion:reduce){@view-transition{navigation:none}}");
    }
    Some(out)
}

/// `--share` for an element that says how much of something it is: Jadpo
/// writes `data-share="037.5"`, and a rule for each digit adds them up, as
/// a page's policy lets no element have styles of its own.
fn shares() -> String {
    let mut out =
        "@property --share{syntax:\"<number>\";inherits:true;initial-value:0}[data-share]{--a:10}"
            .to_string();
    for digit in 0..10 {
        out.push_str(&format!(
            "[data-share^=\"0{digit}\"]{{--a:{digit}}}[data-share*=\"{digit}.\"]{{--b:{digit}}}[data-share$=\".{digit}\"]{{--c:{digit}}}"
        ));
    }
    out.push_str("[data-share]{--share:calc(var(--a)/10 + var(--b)/100 + var(--c)/1000)}");
    out
}

/// One after another, for the first few; the rest come with the last, so
/// nobody waits for a long list.
fn in_turn(of: &str) -> String {
    let mut out = String::new();
    for at in 2..8 {
        out.push_str(&format!(
            "{of}:nth-child({at}){{animation-delay:{}ms}}",
            (at - 1) * 50
        ));
    }
    out.push_str(&format!("{of}:nth-child(n + 8){{animation-delay:350ms}}"));
    out
}

/// The styles for what the app asks for by name. Nothing moves for someone
/// who asks for less motion, on paper, or again when a page brings itself
/// up to date (`data-still`).
fn asked(
    theme: &Theme,
    icons: &[(String, String)],
    (shared, motions): &(bool, BTreeSet<String>),
) -> String {
    let mut out = String::new();
    if !icons.is_empty() {
        out.push_str(".icon{display:inline-block;width:1.25em;height:1.25em;margin-inline-end:.5em;vertical-align:-.25em;background:currentColor;mask:center/contain no-repeat}");
        for (name, served) in icons {
            out.push_str(&format!(
                "[data-icon=\"{name}\"]{{mask-image:url(\"{served}\")}}"
            ));
        }
        out.push_str("@media(forced-colors:active){.icon{background:LinkText}button .icon{background:ButtonText}}");
    }
    if *shared {
        out.push_str(&shares());
    }
    let has = |name: &str| motions.contains(name);
    if has("count") {
        out.push_str("[data-motion=count]>:first-child{position:absolute;width:1px;height:1px;overflow:hidden;clip-path:inset(50%)}[data-motion=count] i{display:inline-grid;font-style:normal;font-variant-numeric:tabular-nums}[data-sign]::before{content:attr(data-sign);white-space:pre}[data-digit]{height:1lh;overflow:clip}[data-digit]::before{content:\"0\\a 1\\a 2\\a 3\\a 4\\a 5\\a 6\\a 7\\a 8\\a 9\";white-space:pre;translate:0 calc(var(--digit)*-1lh)}");
        for digit in 0..10 {
            out.push_str(&format!("[data-digit=\"{digit}\"]{{--digit:{digit}}}"));
        }
    }
    let (mut moves, mut frames) = (String::new(), BTreeSet::new());
    if theme.pages.is_some() {
        moves.push_str("@view-transition{navigation:auto}::view-transition-group(root){animation-duration:.2s}::view-transition-old(root),::view-transition-new(root){animation-duration:.2s}");
    }
    let named = |motion: Motion| match motion {
        Motion::Fade => "fade",
        Motion::Rise => "rise",
    };
    const FIRST: &str = ":root:not([data-still]) ";
    if let Some(motion) = theme.lists.map(named) {
        let each = format!("{FIRST}main :is(.rows>li,.board>li,.records tbody>tr)");
        moves.push_str(&format!(
            "{each}{{animation:jadpo-{motion} .4s ease-out both}}{}",
            in_turn(&each)
        ));
        frames.insert(motion);
    }
    if let Some(motion) = theme.sections.map(named) {
        // A browser without it shows them as they are.
        moves.push_str(&format!(
            "@supports(animation-timeline:view()){{main>section{{animation:jadpo-{motion} linear both;animation-timeline:view();animation-range:entry 0% entry 60%}}}}"
        ));
        frames.insert(motion);
    }
    for motion in ["fade", "rise", "slip"] {
        if has(motion) {
            let each = format!("{FIRST}[data-motion={motion}]");
            moves.push_str(&format!(
                "{each}{{animation:jadpo-{motion} .4s ease-out both}}{}",
                in_turn(&each)
            ));
            frames.insert(motion);
        }
    }
    if has("grow") {
        moves.push_str(&format!(
            "{FIRST}[data-motion=grow]{{animation:jadpo-grow .6s ease-out both}}"
        ));
        frames.insert("grow");
    }
    if has("count") {
        moves.push_str(&format!(
            "{FIRST}[data-digit]::before{{animation:jadpo-count .8s ease-in-out both}}"
        ));
        frames.insert("count");
    }
    for frame in frames {
        moves.push_str(match frame {
            "fade" => "@keyframes jadpo-fade{from{opacity:0}}",
            "rise" => "@keyframes jadpo-rise{from{opacity:0;translate:0 1rem}}",
            "slip" => "@keyframes jadpo-slip{from{opacity:0;translate:1rem}}",
            "grow" => "@keyframes jadpo-grow{from{--share:0}}",
            _ => "@keyframes jadpo-count{from{translate:0}}",
        });
    }
    if !moves.is_empty() {
        out.push_str(&format!(
            "@media screen and (prefers-reduced-motion:no-preference){{{moves}}}"
        ));
    }
    out
}

/// The styles that give Jadpo's look `brand`'s shades.
fn styles(brand: Shade) -> String {
    let light = Shades::of(brand, false).styles();
    let dark = Shades::of(brand, true).styles();
    format!(":root{{{light}}}@media(prefers-color-scheme:dark){{:root{{{dark}}}}}")
}

/// What one brand colour becomes on a light page or a dark one.
#[derive(Debug)]
struct Shades {
    /// The main button, the text on it, and the button pointed at.
    button: Shade,
    on_button: Shade,
    hover: Shade,
    /// A link, and a chosen option's mark.
    mark: Shade,
}

impl Shades {
    fn of(brand: Shade, dark: bool) -> Shades {
        let whole = Lch::of(brand);
        let page = if dark { PAGE_DARK } else { PAGE };
        // A pale brand keeps its colour and takes dark text.
        let mut light_brand = whole.lightness > 0.8;
        let mut button = whole;
        if !light_brand {
            button = button.until(-0.005, |shade| contrast(shade, ON_DARK) >= READABLE);
        }
        if dark && contrast(button.shade(), page) < 2.0 {
            if whole.chroma < 0.03 {
                // Black has no lighter self that is still the brand.
                button = Lch {
                    lightness: 0.96,
                    chroma: 0.0,
                    hue: 0.0,
                };
                light_brand = true;
            } else {
                button = button.until(0.005, |shade| contrast(shade, page) >= 2.0);
            }
        }
        if !dark && light_brand {
            // Else a white brand's button can't be told from the page.
            button = button.until(-0.005, |shade| contrast(shade, page) >= 1.3);
        }
        // Pointed at, it is a little darker; one near black, a little lighter.
        let hover = Lch {
            lightness: button.lightness
                + match button.lightness {
                    dark_enough if dark_enough < 0.25 => 0.14,
                    _ if light_brand => -0.06,
                    _ => -0.07,
                },
            ..button
        };
        // The tint a panel may have behind a link.
        let panel = Lch {
            lightness: if dark { 0.245 } else { 0.957 },
            chroma: if dark {
                whole.chroma.min(0.035)
            } else {
                (whole.chroma * 0.16).min(0.026)
            },
            hue: whole.hue,
        }
        .shade();
        let (step, on_panel) = if dark { (0.005, 4.5) } else { (-0.005, 3.0) };
        let mark = whole.until(step, |shade| {
            contrast(shade, page) >= READABLE && contrast(shade, panel) >= on_panel
        });
        Shades {
            button: button.shade(),
            on_button: if light_brand { ON_LIGHT } else { ON_DARK },
            hover: hover.shade(),
            mark: mark.shade(),
        }
    }

    fn styles(&self) -> String {
        format!(
            "--brand:{};--on-brand:{};--brand-hover:{};--mark:{}",
            hex(self.button),
            hex(self.on_button),
            hex(self.hover),
            hex(self.mark)
        )
    }
}

fn hex([red, green, blue]: Shade) -> String {
    format!("#{red:02x}{green:02x}{blue:02x}")
}

/// A colour in OKLCH: its lightness from 0 to 1, how strong it is, and its
/// hue in radians.
#[derive(Clone, Copy, Debug)]
struct Lch {
    lightness: f64,
    chroma: f64,
    hue: f64,
}

impl Lch {
    fn of(shade: Shade) -> Lch {
        let [r, g, b] = shade.map(linear);
        let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
        let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
        let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
        let a = 1.977_998_495_1 * l - 2.428_592_205 * m + 0.450_593_709_9 * s;
        let b = 0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766 * s;
        Lch {
            lightness: 0.210_454_255_3 * l + 0.793_617_785 * m - 0.004_072_046_8 * s,
            chroma: a.hypot(b),
            hue: b.atan2(a),
        }
    }

    /// The nearest colour a screen shows: as strong as it can be at this
    /// lightness and hue.
    fn shade(self) -> Shade {
        let mut chroma = self.chroma;
        let mut parts = self.linear(chroma);
        while chroma > 0.001 && parts.iter().any(|part| !(-0.0005..=1.0005).contains(part)) {
            chroma *= 0.96;
            parts = self.linear(chroma);
        }
        parts.map(coded)
    }

    fn linear(self, chroma: f64) -> [f64; 3] {
        let (a, b) = (chroma * self.hue.cos(), chroma * self.hue.sin());
        let l = (self.lightness + 0.396_337_777_4 * a + 0.215_803_757_3 * b).powi(3);
        let m = (self.lightness - 0.105_561_345_8 * a - 0.063_854_172_8 * b).powi(3);
        let s = (self.lightness - 0.089_484_177_5 * a - 1.291_485_548 * b).powi(3);
        [
            4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s,
            -1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s,
            -0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701 * s,
        ]
    }

    /// Itself, or the first shade `step` by `step` lighter or darker that
    /// is `enough`.
    fn until(mut self, step: f64, enough: impl Fn(Shade) -> bool) -> Lch {
        while !enough(self.shade()) && (0.0..=1.0).contains(&(self.lightness + step)) {
            self.lightness += step;
        }
        self
    }
}

/// One part of a colour as light, from its number in sRGB.
fn linear(part: u8) -> f64 {
    let part = f64::from(part) / 255.0;
    if part <= 0.04045 {
        part / 12.92
    } else {
        ((part + 0.055) / 1.055).powf(2.4)
    }
}

/// The reverse of [`linear`].
fn coded(light: f64) -> u8 {
    let light = light.clamp(0.0, 1.0);
    let part = if light <= 0.003_130_8 {
        light * 12.92
    } else {
        1.055 * light.powf(1.0 / 2.4) - 0.055
    };
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a part of a colour from 0 to 1 is 0 to 255 here"
    )]
    let part = (part * 255.0).round() as u8;
    part
}

/// WCAG's contrast between two colours, from 1 to 21.
fn contrast(one: Shade, other: Shade) -> f64 {
    let light = |shade: Shade| {
        let [r, g, b] = shade.map(linear);
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (one, other) = (light(one), light(other));
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jadpos_own_green_comes_out_as_its_look_has_it() {
        assert_eq!(
            styles([0x0b, 0x7a, 0x63]),
            ":root{--brand:#0b7a63;--on-brand:#ffffff;--brand-hover:#016450;--mark:#0b7a63}\
             @media(prefers-color-scheme:dark){:root{--brand:#0b7a63;--on-brand:#ffffff;--brand-hover:#016450;--mark:#399880}}"
        );
    }

    #[test]
    fn any_brand_can_be_read_on_a_light_page_and_a_dark_one() {
        let parts = [0, 0x33, 0x66, 0x80, 0x99, 0xcc, 0xff];
        for r in parts {
            for g in parts {
                for b in parts {
                    for dark in [false, true] {
                        let brand = [r, g, b];
                        let page = if dark { PAGE_DARK } else { PAGE };
                        let shades = Shades::of(brand, dark);
                        let told = format!("{} dark={dark}: {shades:?}", hex(brand));
                        assert!(contrast(shades.on_button, shades.button) >= 4.5, "{told}");
                        assert!(contrast(shades.on_button, shades.hover) >= 4.5, "{told}");
                        assert!(contrast(shades.mark, page) >= 4.5, "{told}");
                        assert!(contrast(shades.button, page) >= 1.25, "{told}");
                        assert_ne!(shades.button, shades.hover, "{told}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_brand_that_can_be_read_is_used_as_it_is() {
        for brand in [[0xc8, 0x32, 0x4f], [0x1f, 0x5f, 0xd1], [0xff, 0xd6, 0x00]] {
            assert_eq!(Shades::of(brand, false).button, brand);
        }
        assert_eq!(Shades::of([0xff, 0xd6, 0x00], false).on_button, ON_LIGHT);
    }
}
