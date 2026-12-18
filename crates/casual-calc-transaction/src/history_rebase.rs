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
    if stack.is_empty() {
        return Ok(());
    }
    let mut against = Cow::Borrowed(arrival);
    for i in (0..stack.len()).rev() {
        let step = &stack[i];
        let mut rebase = || -> Result<_, TransformError> {
            let mapped = transform_with_formulas(step, &against, Side::Later, sheets, workbook)?;
            // The next entry runs after this inverse. Express the peer's
            // change in that coordinate system before looking further back.
            if i != 0 && moves_targets(step) {
                against = Cow::Owned(transform_with_formulas(
                    &against,
                    step,
                    Side::Earlier,
                    sheets,
                    workbook,
                )?);
            }
            Ok(mapped)
        };
        match rebase() {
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
