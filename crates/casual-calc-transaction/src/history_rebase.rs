//! Stored inverses use the same coordinates as the optimistic workbook (COL-71).
use std::borrow::Cow;

use casual_calc_model::Workbook;

use crate::{
    History, Operation,
    transform::{SheetNames, Side, TransformError, is_noop, transform_with_formulas},
};

/// Ordinary peer writes leave history alone, including writes to the same cell
/// (docs/69). A rename can move a reference even when its cell stays put.
pub(super) fn moves_targets(op: &Operation) -> bool {
    match op {
        Operation::Batch(ops) => ops.iter().any(moves_targets),
        Operation::InsertRows { .. }
        | Operation::DeleteRows { .. }
        | Operation::InsertColumns { .. }
        | Operation::DeleteColumns { .. }
        | Operation::MoveRows { .. }
        | Operation::MoveColumns { .. }
        | Operation::ShiftCells { .. }
        | Operation::MoveRange { .. }
        | Operation::InsertSheet { .. }
        | Operation::RemoveSheet { .. }
        | Operation::RenameSheet { .. }
        | Operation::MoveSheet { .. } => true,
        _ => false,
    }
}

impl History {
    pub(super) fn rebase(
        &mut self,
        arrival: &Operation,
        sheets: &SheetNames,
        workbook: &mut Workbook,
    ) {
        let before = self.undo.len();
        for (stack, barrier) in [
            (&mut self.undo, &mut self.undo_barrier),
            (&mut self.redo, &mut self.redo_barrier),
        ] {
            if let Err(error) = rebase_stack(stack, arrival, sheets, workbook) {
                *barrier = Some(error);
            }
        }
        if self.undo.len() != before {
            // A mark counts pushes. Removing a target must not pull an older
            // gesture into the next group.
            self.seal();
            self.held_from.set(None);
            self.trim();
        }
    }
}

fn rebase_stack(
    stack: &mut Vec<Operation>,
    arrival: &Operation,
    sheets: &SheetNames,
    workbook: &mut Workbook,
) -> Result<(), TransformError> {
    let mut cursor = HistoryCursor {
        against: Cow::Borrowed(arrival),
        sheets: Cow::Borrowed(sheets),
    };
    for i in (0..stack.len()).rev() {
        match cursor.rebase(&stack[i], i != 0, workbook) {
            Ok(mapped) => stack[i] = mapped,
            Err(error) => {
                // A refusal in history cannot reject an already committed edit.
                // The newer suffix is safe. Never execute the stale prefix.
                stack.drain(..=i);
                stack.retain(|op| !is_noop(op));
                return Err(error);
            }
        }
    }
    stack.retain(|op| !is_noop(op));
    Ok(())
}

/// Both the arriving operation and the tab it addresses must describe the
/// state in which the next inverse was recorded, including inside a group.
struct HistoryCursor<'a> {
    against: Cow<'a, Operation>,
    sheets: Cow<'a, SheetNames>,
}

impl HistoryCursor<'_> {
    fn rebase(
        &mut self,
        step: &Operation,
        more: bool,
        workbook: &mut Workbook,
    ) -> Result<Operation, TransformError> {
        if let Operation::Batch(members) = step {
            let mut mapped = Vec::with_capacity(members.len());
            for (i, member) in members.iter().enumerate() {
                let op = self.rebase(member, more || i + 1 < members.len(), workbook)?;
                if !is_noop(&op) {
                    mapped.push(op);
                }
            }
            return Ok(Operation::Batch(mapped));
        }
        let mapped =
            transform_with_formulas(step, &self.against, Side::Later, &self.sheets, workbook)?;
        if more && moves_targets(step) {
            self.against = Cow::Owned(transform_with_formulas(
                &self.against,
                step,
                Side::Earlier,
                &self.sheets,
                workbook,
            )?);
            self.advance_tabs(step)?;
        }
        Ok(mapped)
    }

    fn advance_tabs(&mut self, step: &Operation) -> Result<(), TransformError> {
        let len = self.sheets.len();
        match step {
            Operation::InsertSheet { index, sheet } => {
                self.sheets
                    .to_mut()
                    .insert((*index).min(len), (sheet.name.clone(), sheet.id));
            }
            Operation::RemoveSheet { index } if *index < len => {
                self.sheets.to_mut().remove(*index);
            }
            Operation::MoveSheet { from, to } if *from < len && *to < len => {
                let sheets = self.sheets.to_mut();
                let moved = sheets.remove(*from);
                sheets.insert(*to, moved);
            }
            Operation::RenameSheet { index, name } if *index < len => {
                self.sheets.to_mut()[*index].0.clone_from(name);
            }
            Operation::RemoveSheet { .. }
            | Operation::MoveSheet { .. }
            | Operation::RenameSheet { .. } => {
                return Err(TransformError::Unsupported {
                    subject: "history",
                    against: "invalid sheet index",
                });
            }
            _ => {}
        }
        Ok(())
    }
}
