//! Kerning: how much nearer than usual two letters stand, as in `AV`, by the font's own tables.
//!
//! Pairs only, which is what fonts use for letters side by side: the feature `kern` of `GPOS`, or the old
//! `kern` table of a font without that. What a font does by context, with marks or for other languages of
//! a script is left out.

use std::collections::BTreeMap;

use skrifa::raw::tables::gpos::{PairPos, PositionSubtables, ValueRecord};
use skrifa::raw::tables::kern::SubtableKind;
use skrifa::raw::types::BigEndian;
use skrifa::raw::{ReadError, TableProvider as _};
use skrifa::{FontRef, GlyphId, Tag};

/// Lookups followed for one pair: fonts have a few. A bound on the work that a hostile one makes.
const MAX_LOOKUPS: usize = 32;
const MAX_SUBTABLES: usize = 256;

/// Which lookups of a font are for kerning, by script.
#[derive(Debug, Default)]
pub(crate) struct Kerning(BTreeMap<Tag, Vec<u16>>);

/// The script that a letter is of, as fonts name them. Signs and digits go with the letters beside them,
/// and here with the Latin ones.
const fn script(c: char) -> Tag {
    match c {
        '\u{370}'..='\u{3ff}' | '\u{1f00}'..='\u{1fff}' => Tag::new(b"grek"),
        '\u{400}'..='\u{52f}' => Tag::new(b"cyrl"),
        _ => Tag::new(b"latn"),
    }
}

impl Kerning {
    /// How much more room there is between two glyphs, in units of the font. `first` is the first one's
    /// character.
    pub(crate) fn between(
        &mut self,
        font: &FontRef<'_>,
        first: char,
        pair: (GlyphId, GlyphId),
    ) -> i32 {
        let script = script(first);
        let lookups =
            self.0.entry(script).or_insert_with(|| lookups(font, script).unwrap_or_default());
        if lookups.is_empty() { old(font, pair) } else { by_lookups(font, lookups, pair) }
    }
}

/// The lookups of the feature `kern` for a script, in its usual language.
fn lookups(font: &FontRef<'_>, script: Tag) -> Result<Vec<u16>, ReadError> {
    let gpos = font.gpos()?;
    let scripts = gpos.script_list()?;
    let Some(selected) = scripts.select(&[script]) else {
        return Ok(Vec::new());
    };
    let Some(language) = scripts.get(selected.index)?.default_lang_sys() else {
        return Ok(Vec::new());
    };
    let (language, features) = (language?, gpos.feature_list()?);
    let mut found = Vec::new();
    for index in language.feature_indices() {
        let feature = features.get(index.get())?;
        if feature.tag == Tag::new(b"kern") {
            found.extend(feature.lookup_list_indices().iter().map(BigEndian::get));
        }
    }
    // They are applied in the order of the list, and each once.
    found.sort_unstable();
    found.dedup();
    found.truncate(MAX_LOOKUPS);
    Ok(found)
}

fn by_lookups(font: &FontRef<'_>, lookups: &[u16], pair: (GlyphId, GlyphId)) -> i32 {
    let Ok(list) = font.gpos().and_then(|gpos| gpos.lookup_list()) else {
        return 0;
    };
    lookups.iter().fold(0_i32, |sum, &index| {
        let lookup = list.lookups().get(index.into());
        let Ok(PositionSubtables::Pair(tables)) = lookup.and_then(|lookup| lookup.subtables())
        else {
            return sum;
        };
        // The first that knows the pair has the say.
        let known =
            tables.iter().take(MAX_SUBTABLES).find_map(|table| in_table(&table.ok()?, pair));
        sum.saturating_add(known.unwrap_or(0))
    })
}

/// `None` if this table says nothing of the pair, and the next is asked.
fn in_table(table: &PairPos<'_>, (first, second): (GlyphId, GlyphId)) -> Option<i32> {
    let advance = |value: &ValueRecord<'_>| value.x_advance().unwrap_or(0).into();
    match table {
        PairPos::Format1(table) => {
            let set = table.coverage().ok()?.get(first)?;
            let set = table.pair_sets().get(usize::try_from(set).ok()?).ok()?;
            let record = set.find_pair_value_record(second.try_into().ok()?)?;
            Some(advance(record.value_record1()))
        }
        PairPos::Format2(table) => {
            table.coverage().ok()?.get(first)?;
            let first = table.class_def1().ok()?.get(first).try_into().ok()?;
            let second = table.class_def2().ok()?.get(second).try_into().ok()?;
            let [value, _] = table.class_value_records().get(first, second)?;
            Some(advance(&value))
        }
        // For fonts with more glyphs than these numbers reach. None was seen.
        PairPos::Format3(_) | PairPos::Format4(_) => None,
    }
}

/// By the table that fonts had before `GPOS`.
fn old(font: &FontRef<'_>, (first, second): (GlyphId, GlyphId)) -> i32 {
    let Ok(kern) = font.kern() else {
        return 0;
    };
    let tables = kern.subtables().take(MAX_LOOKUPS).filter_map(Result::ok);
    let tables = tables.filter(|table| table.is_horizontal() && !table.is_cross_stream());
    let values = tables.filter_map(|table| match table.kind().ok()? {
        SubtableKind::Format0(table) => table.kerning(first, second),
        SubtableKind::Format2(table) => table.kerning(first, second),
        SubtableKind::Format3(table) => table.kerning(first, second),
        SubtableKind::Format1(_) => None,
    });
    values.fold(0_i32, i32::saturating_add)
}
