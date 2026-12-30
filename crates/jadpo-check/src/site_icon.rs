//! `icon.png`, beside `app.jadpo`: what a browser shows on a page's tab, and
//! a phone on its home screen (area 22, "The site's icon").

use jadpo_db::{Db, Project, SITE_ICON};
use jadpo_diag::{Diagnostic, Span, rule};

use crate::journeys::{drawing, picture};

/// Its least and most width in pixels: a phone's home screen shows one 180
/// wide, and nothing shows one wider than 512.
const SIZES: std::ops::RangeInclusive<u32> = 180..=1024;

/// The most bytes it has, since it loads with a visitor's first page.
const LIMIT: usize = 200_000;

/// What is wrong with the app's icon, when it has one.
pub fn problem(db: &dyn Db, project: Project) -> Option<Diagnostic> {
    let bytes = picture(db, project, SITE_ICON)?;
    let (title, reason, next) = match drawing(&bytes) {
        Some(icon) if icon.media == "image/png" => {
            if icon.width != icon.height {
                (
                    format!(
                        "`icon.png` is {} by {} pixels, not square",
                        icon.width, icon.height
                    ),
                    "A browser's tab and a phone's home screen both have a square for it, and would squash it.",
                    "Make it as wide as it is tall: 512 by 512 pixels suits everything",
                )
            } else if !SIZES.contains(&icon.width) {
                (
                    format!(
                        "`icon.png` is {} pixels wide, and it must be from 180 to 1,024",
                        icon.width
                    ),
                    "A phone's home screen shows it 180 pixels wide. A smaller one looks blurred there, and a larger one only takes longer to load.",
                    "Save it at 512 by 512 pixels",
                )
            } else if bytes.len() > LIMIT {
                (
                    format!(
                        "`icon.png` is {} KB, and an icon is at most 200 KB",
                        bytes.len() / 1000
                    ),
                    "It loads with the first page someone opens.",
                    "Save it at 512 by 512 pixels with fewer colours",
                )
            } else {
                return None;
            }
        }
        _ => (
            "`icon.png` isn't a PNG".to_string(),
            "What a file is comes from what is in it, whatever its name ends in. Every browser and phone shows a PNG.",
            "Save it again as a PNG",
        ),
    };
    let problem = Diagnostic::new(&rule::PAGE_PART_INVALID, title)
        .at(Span::new(SITE_ICON, 0, 0), "")
        .reason(reason)
        .next(next);
    Some(problem)
}
