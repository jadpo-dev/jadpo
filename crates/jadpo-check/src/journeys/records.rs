//! What a page draws of its records besides their fields (area 22, "Showing
//! records"): the stages one has been through, and a chart of a list's
//! numbers.

use jadpo_diag::{Span, rule};
use jadpo_syntax::ast;

use super::Reader;
use super::general::shown;
use crate::types::{Def, FieldDef, Prim, Ty, TypeView};

/// The stages a record has been through: its field that lists them, and
/// which of each one's fields is the stage and which is when.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Timeline {
    pub field: String,
    /// What each in the list is.
    pub item: String,
    pub stage: String,
    pub at: String,
}

/// A chart of a list: the field its numbers go along, and the one that
/// holds them.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Chart {
    /// What each row is.
    pub item: String,
    pub across: String,
    pub up: String,
}

impl Reader<'_> {
    /// `timeline: OrderView.changes`.
    pub(super) fn timeline(
        &mut self,
        member: &ast::Member,
        key: Span,
        output: &str,
    ) -> Option<Timeline> {
        let value = member.value();
        let span = value.as_ref().map_or(key.clone(), |value| self.span(value));
        let (field, item) = self.listed("timeline", value.as_ref(), key, output)?;
        let held = self.lookup.fields(&item).unwrap_or_default();
        let only = |is: &dyn Fn(&Ty) -> bool| {
            let mut found = held
                .iter()
                .filter(|field| !matches!(field.declared, Ty::Nullable(_)) && is(&field.declared));
            let first = found.next()?;
            found.next().is_none().then(|| first.name.clone())
        };
        let stage = only(&|ty| {
            let Ty::Named(name) = self.lookup.structure(ty) else {
                return false;
            };
            matches!(self.lookup.def(&name), Some(Def::Enum { .. })) && shown(self.lookup, ty)
        });
        let at = only(&|ty| {
            matches!(
                self.lookup.representation(ty),
                Some(Prim::Instant | Prim::CalendarDate)
            )
        });
        if let (Some(stage), Some(at)) = (stage, at) {
            return Some(Timeline {
                field,
                item,
                stage,
                at,
            });
        }
        self.report(
            &rule::PAGE_PART_INVALID,
            format!("`{item}` doesn't say one stage and when it was"),
            (span, "not stages and their times"),
            "A timeline shows each stage a record reached beside the time it did, so what it lists has one enum and one time, and always has both.",
            format!("Give `{item}` one field that is an enum, and one that is an `Instant` or a `CalendarDate`"),
        );
        None
    }

    /// `chart: { across: MonthRow.month up: MonthRow.calls }`, of the rows
    /// a page lists, each an `item`; `None` when it lists none, or only some
    /// of them.
    pub(super) fn chart(
        &mut self,
        member: &ast::Member,
        key: Span,
        item: Option<&str>,
    ) -> Option<Chart> {
        let Some(item) = item else {
            self.report(
                &rule::PAGE_PART_INVALID,
                "`chart:` has no whole list to draw",
                (key, "not a page with all its rows"),
                "A chart is of every row a page lists. A route that returns a `Page` gives some of them at a time, and a component draws its own.",
                "Load a route that returns a `List`, or add `rows:`, or remove `chart:`",
            );
            return None;
        };
        let before = self.out.len();
        let (mut across, mut up) = (None, None);
        for (what, entry, at) in self.items(member.block(), "a chart", &["across", "up"], &[]) {
            match what {
                "across" => across = self.charted(&entry, at, item, true),
                _ => up = self.charted(&entry, at, item, false),
            }
        }
        if let (Some(across), Some(up)) = (across, up) {
            return Some(Chart {
                item: item.to_string(),
                across,
                up,
            });
        }
        if self.out.len() == before {
            self.report(
                &rule::PAGE_PART_INVALID,
                "`chart:` doesn't say what to draw",
                (key, "needs `across:` and `up:`"),
                "A chart has a number for each row, and says what each is of.",
                format!("Write `chart: {{ across: {item}.<field> up: {item}.<field> }}`"),
            );
        }
        None
    }

    /// The field of `item` a chart goes `across`, or the one with its
    /// numbers.
    fn charted(
        &mut self,
        member: &ast::Member,
        key: Span,
        item: &str,
        across: bool,
    ) -> Option<String> {
        let value = member.value();
        let span = value.as_ref().map_or(key, |value| self.span(value));
        let named = self.field_of(value.as_ref(), item);
        let fits = |field: &&FieldDef| {
            let ty = field.declared.strip_nullable();
            match across {
                true => shown(self.lookup, ty),
                false => matches!(
                    self.lookup.representation(ty),
                    Some(Prim::Int | Prim::Decimal | Prim::Money | Prim::Duration)
                ),
            }
        };
        let all: Vec<String> = self
            .lookup
            .fields(item)
            .unwrap_or_default()
            .iter()
            .filter(fits)
            .map(|field| field.name.clone())
            .collect();
        let found = named.filter(|named| all.contains(named));
        if found.is_none() {
            let (word, not, why) = match across {
                true => (
                    "across",
                    "not a single value people read",
                    "A chart goes along what each number is of: a name, a date or a stage.",
                ),
                false => (
                    "up",
                    "not a number its route returns",
                    "A chart draws a number, an amount of money or a length of time.",
                ),
            };
            let all: Vec<String> = all.iter().map(|held| format!("`{item}.{held}`")).collect();
            self.report(
                &rule::PAGE_PART_INVALID,
                format!("`{word}:` can't be drawn"),
                (span, not),
                why,
                match all.is_empty() {
                    true => format!("Give `{item}` a field that holds one, and name it here"),
                    false => format!("Use {}", crate::or_list(&all)),
                },
            );
        }
        found
    }
}
