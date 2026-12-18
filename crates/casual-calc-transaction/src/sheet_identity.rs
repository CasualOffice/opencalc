//! Stable identities for created sheets and ordered insertions (COL-70).
use std::{borrow::Cow, collections::BTreeSet};

use crate::{Operation, transform::SheetNames};

use casual_calc_model::{Id, Sheet, SheetId, Workbook};

/// Assign an unused id and name before recording an insertion. Keeping a free
/// pair unchanged matters for undo, which restores the original sheet.
pub fn prepare_sheet_insert(workbook: &Workbook, sheet: &mut Sheet) {
    if workbook.sheets.iter().any(|s| s.id == sheet.id) {
        let ids: BTreeSet<_> = workbook.sheets.iter().map(|s| s.id).collect();
        let mut candidate = sheet.id.0.get();
        while ids.contains(&sheet.id) {
            candidate = candidate.wrapping_add(1).max(1);
            sheet.id = SheetId(Id::new(candidate).expect("nonzero candidate"));
        }
    }
    if workbook
        .sheets
        .iter()
        .any(|s| s.name.eq_ignore_ascii_case(&sheet.name))
    {
        sheet.name = if let Some(n) = sheet
            .name
            .strip_prefix("Sheet")
            .and_then(|n| n.parse::<u32>().ok())
        {
            let used = workbook
                .sheets
                .iter()
                .map(|s| s.name.to_ascii_lowercase())
                .collect::<BTreeSet<_>>();
            let mut next = u64::from(n) + 1;
            while used.contains(&format!("sheet{next}")) {
                next += 1;
            }
            format!("Sheet{next}")
        } else {
            sheet_copy_name(workbook, &sheet.name)
        };
    }
}

/// Pick the first free copy suffix that fits an Excel tab name.
#[must_use]
pub fn sheet_copy_name(workbook: &Workbook, base: &str) -> String {
    with_suffix(base, workbook.sheets.iter().map(|s| s.name.as_str()), |n| {
        format!(" ({n})")
    })
}

/// A pending copy already owns "Name (2)" on its author, but the server
/// hasn't seen it. Use a separate sequence for concurrent insertions. When a
/// third author meets both earlier inserts, continue the same sequence.
pub(super) fn concurrent_name<'a>(base: &str, names: impl Iterator<Item = &'a str>) -> String {
    let stem = match base.rsplit_once('-') {
        Some((stem, n)) if n.parse::<u32>().is_ok() => stem,
        _ => base,
    };
    with_suffix(stem, names, |n| format!("-{n}"))
}

fn with_suffix<'a>(
    base: &str,
    names: impl Iterator<Item = &'a str>,
    suffix: impl Fn(u64) -> String,
) -> String {
    const TAB_LIMIT: usize = 31;
    let used: BTreeSet<_> = names.map(str::to_ascii_lowercase).collect();
    for n in 2u64.. {
        let suffix = suffix(n);
        let mut room = TAB_LIMIT - suffix.len();
        let stem: String = base
            .chars()
            .take_while(|c| {
                if c.len_utf16() > room {
                    return false;
                }
                room -= c.len_utf16();
                true
            })
            .collect();
        let name = stem + &suffix;
        if !used.contains(&name.to_ascii_lowercase()) {
            return name;
        }
    }
    unreachable!("a finite sheet list cannot occupy every suffix")
}

/// Keep newly allocated names visible to the rest of the same submission or batch.
pub(super) fn record_inserts(names: &mut Cow<'_, SheetNames>, op: &Operation) {
    match op {
        Operation::InsertSheet { index, sheet } => {
            let at = (*index).min(names.len());
            names.to_mut().insert(at, (sheet.name.clone(), sheet.id));
        }
        Operation::Batch(members) => {
            for member in members {
                record_inserts(names, member);
            }
        }
        _ => {}
    }
}
