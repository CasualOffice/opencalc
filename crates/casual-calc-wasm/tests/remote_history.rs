use casual_calc_transaction::{protocol::ClientMessage, session::Submission};
use casual_calc_wasm::*;

fn flush() -> Submission {
    let ClientMessage::Submit(chunk) = serde_json::from_str(&collab_flush()).unwrap() else {
        panic!("expected a submission");
    };
    chunk
}

fn peer(edit: impl FnOnce()) -> Submission {
    session_new();
    collab_begin(1.0, 0.0);
    edit();
    let edits = flush();
    collab_end();
    session_new();
    collab_begin(2.0, 0.0);
    edits
}

fn receive(chunk: &Submission) {
    for op in &chunk.ops {
        collab_receive(&serde_json::to_string(op).unwrap(), collab_revision() + 1.0).unwrap();
    }
}

#[test]
fn undo_follows_the_cell_and_transmits_the_shifted_address() {
    let edits = peer(|| {
        session_insert_rows(0, 0, 1).unwrap();
        session_set_cell(0, 4, 0, "99").unwrap();
    });
    session_set_cell(0, 4, 0, "11").unwrap();
    let mine = flush();
    collab_acknowledge(mine.seq as f64, 1.0);
    receive(&edits);
    session_undo().unwrap();
    assert_eq!(session_cell_input(0, 4, 0), "99");
    assert_eq!(session_cell_input(0, 5, 0), "");
    let undo = flush();
    collab_end();
    session_new();
    collab_begin(3.0, 0.0);
    receive(&mine);
    receive(&edits);
    receive(&undo);
    assert_eq!(session_cell_input(0, 4, 0), "99");
    assert_eq!(session_cell_input(0, 5, 0), "");
    collab_end();
    session_open(&session_save().unwrap()).unwrap();
    assert_eq!(session_cell_input(0, 4, 0), "99");
    assert_eq!(session_cell_input(0, 5, 0), "");
}

#[test]
fn redo_tracks_columns_and_never_replays_a_peer_write() {
    let edits = peer(|| {
        session_insert_columns(0, 0, 2).unwrap();
        session_set_cell(0, 1, 0, "33").unwrap();
    });
    session_set_cell(0, 1, 0, "44").unwrap();
    session_undo().unwrap();
    let mine = flush();
    collab_acknowledge(mine.seq as f64, 2.0);
    receive(&edits);
    assert!(collab_flush().is_empty());
    session_redo().unwrap();
    assert_eq!(session_cell_input(0, 1, 0), "33");
    assert_eq!(session_cell_input(0, 1, 2), "44");
    collab_end();
}

#[test]
fn deleting_the_target_does_not_retarget_undo_to_its_successor() {
    let edits = peer(|| session_delete_rows(0, 1, 1).unwrap());
    session_set_cell(0, 2, 0, "9").unwrap();
    session_clear_history();
    session_set_cell(0, 1, 0, "7").unwrap();
    let mine = flush();
    collab_acknowledge(mine.seq as f64, 2.0);
    receive(&edits);
    session_undo().unwrap();
    assert_eq!(session_cell_input(0, 1, 0), "9");
    assert!(collab_flush().is_empty());
    collab_end();
}

#[test]
fn grouped_undo_restores_a_shifted_formula_and_redo_reapplies_the_group() {
    let edits = peer(|| session_insert_rows(0, 0, 1).unwrap());
    session_set_cell(0, 4, 0, "=B5").unwrap();
    session_clear_history();
    let mark = session_undo_mark();
    session_set_cell(0, 4, 0, "10").unwrap();
    session_set_cell(0, 4, 1, "20").unwrap();
    assert!(session_group_undo_since(mark));
    let mine = flush();
    collab_acknowledge(mine.seq as f64, 3.0);
    receive(&edits);
    session_undo().unwrap();
    assert_eq!(session_cell_input(0, 5, 0), "=B6");
    assert_eq!(session_cell_input(0, 5, 1), "");
    assert!(!session_can_undo());
    session_redo().unwrap();
    assert_eq!(session_cell_input(0, 5, 0), "10");
    assert_eq!(session_cell_input(0, 5, 1), "20");
    collab_end();
}

#[test]
fn older_history_sees_the_peer_insertion_after_reversing_a_local_insertion() {
    let edits = peer(|| session_insert_rows(0, 5, 1).unwrap());
    session_set_cell(0, 4, 0, "10").unwrap();
    session_insert_rows(0, 0, 2).unwrap();
    let mine = flush();
    collab_acknowledge(mine.seq as f64, 2.0);
    receive(&edits);
    assert_eq!(session_cell_input(0, 7, 0), "10");
    session_undo().unwrap();
    assert_eq!(session_cell_input(0, 5, 0), "10");
    session_undo().unwrap();
    assert_eq!(session_cell_input(0, 5, 0), "");
    collab_end();
}

#[test]
fn unflushed_local_insert_changes_where_the_remote_insert_lands() {
    let edits = peer(|| session_insert_rows(0, 2, 1).unwrap());
    session_insert_rows(0, 0, 1).unwrap();
    session_set_cell(0, 2, 0, "7").unwrap();
    receive(&edits);
    assert_eq!(session_cell_input(0, 2, 0), "7");
    session_undo().unwrap();
    assert_eq!(session_cell_input(0, 2, 0), "");
    assert_eq!(flush().ops.len(), 3);
    collab_end();
}

#[test]
fn same_cell_overwrite_keeps_the_existing_undo_policy() {
    let edits = peer(|| session_set_cell(0, 4, 0, "99").unwrap());
    session_set_cell(0, 4, 0, "11").unwrap();
    let mine = flush();
    collab_acknowledge(mine.seq as f64, 1.0);
    receive(&edits);
    assert_eq!(session_cell_input(0, 4, 0), "99");
    session_undo().unwrap();
    assert_eq!(session_cell_input(0, 4, 0), "");
    collab_end();
}

#[test]
fn restored_row_and_its_cells_follow_a_peer_insert_at_the_same_boundary() {
    let edits = peer(|| {
        session_insert_rows(0, 0, 1).unwrap();
        session_set_cell(0, 0, 0, "99").unwrap();
    });
    session_set_cell(0, 0, 0, "11").unwrap();
    session_set_cell(0, 1, 0, "22").unwrap();
    session_clear_history();
    session_delete_rows(0, 0, 1).unwrap();
    let mine = flush();
    collab_acknowledge(mine.seq as f64, 3.0);
    receive(&edits);
    let values = || [0, 1, 2].map(|row| session_cell_input(0, row, 0));
    session_undo().unwrap();
    assert_eq!(values(), ["99", "11", "22"]);
    let undo = flush();
    session_redo().unwrap();
    assert_eq!(values(), ["99", "22", ""]);
    collab_end();
    session_new();
    collab_begin(3.0, 0.0);
    receive(&mine);
    receive(&edits);
    receive(&undo);
    assert_eq!(values(), ["99", "11", "22"]);
    collab_end();
}

#[test]
fn restored_columns_follow_a_wider_peer_insert() {
    let edits = peer(|| {
        session_insert_columns(0, 1, 2).unwrap();
        session_set_cell(0, 0, 1, "99").unwrap();
        session_set_cell(0, 0, 2, "88").unwrap();
    });
    session_set_cell(0, 0, 1, "11").unwrap();
    session_set_cell(0, 0, 2, "22").unwrap();
    session_delete_columns(0, 1, 1).unwrap();
    let mine = flush();
    collab_acknowledge(mine.seq as f64, 3.0);
    receive(&edits);
    session_undo().unwrap();
    assert_eq!(
        [1, 2, 3, 4].map(|col| session_cell_input(0, 0, col)),
        ["99", "88", "11", "22"]
    );
    collab_end();
}

fn undo_across_tabs(grouped: bool, target: usize, expected: &str) {
    session_new();
    session_add_sheet().unwrap();
    session_add_sheet().unwrap();
    for (index, name) in ["S", "T", "U"].iter().enumerate() {
        session_rename_sheet(index, name).unwrap();
    }
    session_set_cell(0, 0, 1, "=T!$A$1").unwrap();
    let base = session_snapshot().unwrap();
    collab_begin(1.0, 0.0);
    let insert_tab = || {
        if grouped {
            session_add_sheet().unwrap();
            session_move_sheet(3, 1).unwrap();
        } else {
            session_duplicate_sheet(0).unwrap();
        }
    };
    session_set_cell(0, 0, 1, "42").unwrap();
    insert_tab();
    let init = flush();
    collab_acknowledge(init.seq as f64, init.ops.len() as f64);
    session_insert_rows(target, 0, 1).unwrap();
    let edits = flush();
    collab_end();
    session_load_snapshot(&base).unwrap();
    collab_begin(2.0, 0.0);
    let mark = session_undo_mark();
    session_set_cell(0, 0, 1, "42").unwrap();
    insert_tab();
    if grouped {
        assert!(session_group_undo_since(mark));
    }
    let mine = flush();
    collab_acknowledge(mine.seq as f64, mine.ops.len() as f64);
    receive(&edits);
    if !grouped {
        session_undo().unwrap();
    }
    session_undo().unwrap();
    assert_eq!(session_sheet_names(), r#"["S","T","U"]"#);
    assert_eq!(session_cell_input(0, 0, 1), expected);
    collab_end();
}

#[test]
fn older_inverse_uses_the_tab_order_after_removing_a_middle_tab() {
    undo_across_tabs(false, 3, "=T!$A$1");
    undo_across_tabs(false, 2, "=T!$A$2");
}

#[test]
fn grouped_inverse_tracks_tab_order_between_its_members() {
    undo_across_tabs(true, 3, "=T!$A$1");
    undo_across_tabs(true, 2, "=T!$A$2");
}
