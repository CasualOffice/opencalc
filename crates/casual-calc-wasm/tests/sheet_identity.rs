use casual_calc_model::Workbook;
use casual_calc_transaction::{
    protocol::ClientMessage,
    session::{Commit, ServerSession, Submission},
    wire::WireOperation,
};
use casual_calc_wasm::*;

fn flush() -> Submission {
    let ClientMessage::Submit(chunk) = serde_json::from_str(&collab_flush()).unwrap() else {
        panic!("expected a submission");
    };
    chunk
}

fn check_book() -> Vec<u8> {
    let snapshot = session_snapshot().unwrap();
    let wb = Workbook::from_snapshot(&snapshot).unwrap();
    let names = session_sheet_names();
    let mut ids = std::collections::BTreeSet::new();
    let mut used = std::collections::BTreeSet::new();
    for sheet in &wb.sheets {
        assert!(ids.insert(sheet.id), "duplicate id for {}", sheet.name);
        assert!(
            used.insert(sheet.name.to_lowercase()),
            "duplicate {}",
            sheet.name
        );
    }
    session_open(&session_save().unwrap()).unwrap();
    assert_eq!(session_sheet_names(), names);
    session_load_snapshot(&snapshot).unwrap();
    assert_eq!(session_sheet_names(), names);
    snapshot
}

#[test]
fn add_after_removing_a_middle_sheet_preserves_the_survivor() {
    session_new();
    session_add_sheet().unwrap();
    session_add_sheet().unwrap();
    session_set_cell(2, 0, 0, "12").unwrap();
    session_delete_sheet(1).unwrap();
    let before = Workbook::from_snapshot(&session_snapshot().unwrap()).unwrap();
    session_add_sheet().unwrap();
    assert_eq!(session_sheet_names(), r#"["Sheet1","Sheet3","Sheet4"]"#);
    session_undo().unwrap();
    session_redo().unwrap();
    let after = Workbook::from_snapshot(&check_book()).unwrap();
    assert_eq!(before.sheets[1].id, after.sheets[1].id);
    assert_eq!(session_cell_input(1, 0, 0), "12");
}

#[test]
fn copy_after_deletion_and_case_variants_get_fresh_names_and_ids() {
    session_new();
    session_rename_sheet(0, "sHeEt2").unwrap();
    session_add_sheet().unwrap();
    assert_eq!(session_sheet_names(), r#"["sHeEt2","Sheet3"]"#);
    session_duplicate_sheet(0).unwrap();
    session_delete_sheet(2).unwrap();
    session_duplicate_sheet(0).unwrap();
    check_book();
}

#[test]
fn two_optimistic_adds_match_server_order_resend_and_replay() {
    session_new();
    let (server, base, log) = concurrent_submissions(
        || {
            session_add_sheet().unwrap();
        },
        || {
            session_add_sheet().unwrap();
            session_set_cell(1, 0, 0, "27").unwrap();
            session_add_sheet().unwrap();
            session_set_cell(2, 0, 0, "51").unwrap();
            session_duplicate_sheet(1).unwrap();
        },
    );
    assert_eq!(session_cell_input(2, 0, 0), "27");
    assert_eq!(session_cell_input(3, 0, 0), "27");
    assert_eq!(session_cell_input(4, 0, 0), "51");
    let expected = server.to_snapshot().unwrap();
    assert_eq!(check_book(), expected);
    replay(&base, &log);
    assert_eq!(check_book(), expected);
}

#[test]
fn replaying_a_log_with_repeated_generated_identity_stays_exportable() {
    session_new();
    let base = session_snapshot().unwrap();
    collab_begin(1.0, 0.0);
    session_add_sheet().unwrap();
    let wire = serde_json::to_string(&flush().ops[0]).unwrap();
    collab_end();
    session_load_snapshot(&base).unwrap();
    collab_begin(2.0, 0.0);
    collab_receive(&wire, 1.0).unwrap();
    collab_receive(&wire, 2.0).unwrap();
    collab_end();
    check_book();
}

#[test]
fn copy_suffix_fits_at_a_unicode_boundary() {
    session_new();
    session_rename_sheet(0, &format!("{}🐈xyz", "x".repeat(26))).unwrap();
    session_duplicate_sheet(0).unwrap();
    session_duplicate_sheet(0).unwrap();
    let wb = Workbook::from_snapshot(&check_book()).unwrap();
    assert_eq!(wb.sheets[1].name, format!("{} (3)", "x".repeat(26)));
    assert_eq!(wb.sheets[2].name, format!("{} (2)", "x".repeat(26)));
}

#[test]
fn third_insertion_follows_the_two_already_accepted_tabs() {
    session_new();
    let base = session_snapshot().unwrap();
    let mut server = ServerSession::new();
    let mut wb = Workbook::from_snapshot(&base).unwrap();
    let mut log = Vec::new();
    for client in 1..=3 {
        session_load_snapshot(&base).unwrap();
        collab_begin(f64::from(client), 0.0);
        session_add_sheet().unwrap();
        let batch = flush();
        for (revision, wire) in log.iter().enumerate() {
            collab_receive(&serde_json::to_string(wire).unwrap(), (revision + 1) as f64).unwrap();
        }
        let Commit::Applied { ops, .. } = server.commit(&mut wb, &batch).unwrap() else {
            panic!()
        };
        log.extend(ops);
        collab_end();
        assert_eq!(
            session_sheet_names(),
            serde_json::to_string(&wb.sheets.iter().map(|s| &s.name).collect::<Vec<_>>()).unwrap()
        );
        assert_eq!(check_book(), wb.to_snapshot().unwrap());
    }
}

fn concurrent_submissions(
    first: impl FnOnce(),
    second: impl FnOnce(),
) -> (Workbook, Vec<u8>, Vec<WireOperation>) {
    let base = session_snapshot().unwrap();
    let mut server = ServerSession::new();
    let mut wb = Workbook::from_snapshot(&base).unwrap();
    collab_begin(11.0, 0.0);
    first();
    let a = flush();
    collab_end();
    session_load_snapshot(&base).unwrap();
    collab_begin(22.0, 0.0);
    second();
    let b = flush();
    let Commit::Applied { ops: mut log, .. } = server.commit(&mut wb, &a).unwrap() else {
        panic!()
    };
    for (index, op) in log.iter().enumerate() {
        collab_receive(&serde_json::to_string(op).unwrap(), (index + 1) as f64).unwrap();
    }
    let Commit::Applied { ops, .. } = server.commit(&mut wb, &b).unwrap() else {
        panic!()
    };
    let pending: Vec<ClientMessage> = serde_json::from_str(&collab_resend()).unwrap();
    let ClientMessage::Submit(retry) = &pending[0] else {
        panic!()
    };
    assert_eq!(retry.ops, ops);
    log.extend(ops);
    collab_acknowledge(b.seq as f64, log.len() as f64);
    collab_end();
    (wb, base, log)
}

fn replay(base: &[u8], log: &[WireOperation]) {
    session_load_snapshot(base).unwrap();
    collab_begin(33.0, 0.0);
    for (index, op) in log.iter().enumerate() {
        collab_receive(&serde_json::to_string(op).unwrap(), (index + 1) as f64).unwrap();
    }
    collab_end();
}

#[test]
fn conflict_keeps_preexisting_formula_bound_to_the_first_tab() {
    session_new();
    session_set_cell(0, 0, 0, "=Sheet2!A1").unwrap();
    let (server, base, log) = concurrent_submissions(
        || {
            session_add_sheet().unwrap();
            session_set_cell(1, 0, 0, "11").unwrap();
        },
        || {
            session_add_sheet().unwrap();
            session_set_cell(1, 0, 0, "22").unwrap();
            session_set_cell(0, 0, 1, "=Sheet2!A1").unwrap();
        },
    );
    let check = || {
        assert_eq!(session_cell_input(0, 0, 0), "=Sheet2!A1");
        assert_eq!(session_evaluate(0, "A1"), "11");
        assert_eq!(session_cell_input(0, 0, 1), "=Sheet2!A1");
        assert_eq!(session_evaluate(0, "B1"), "11");
        assert_eq!(session_cell_input(2, 0, 0), "22");
    };
    check();
    replay(&base, &log);
    check();
    session_load_snapshot(&server.to_snapshot().unwrap()).unwrap();
    check();
}

#[test]
fn long_copies_in_one_submission_reserve_distinct_conflict_names() {
    session_new();
    session_rename_sheet(0, &"x".repeat(31)).unwrap();
    let copy_twice = || {
        session_duplicate_sheet(0).unwrap();
        session_duplicate_sheet(0).unwrap();
    };
    let (server, base, log) = concurrent_submissions(copy_twice, copy_twice);
    let expected = server.to_snapshot().unwrap();
    assert_eq!(check_book(), expected);
    replay(&base, &log);
    assert_eq!(check_book(), expected);
}

#[test]
fn restore_keeps_names_that_a_retained_tab_temporarily_occupies() {
    session_new();
    session_add_sheet().unwrap();
    session_set_cell(1, 0, 0, "17").unwrap();
    session_set_cell(0, 0, 0, "=Sheet2!A1").unwrap();
    let saved = Workbook::from_snapshot(&session_snapshot().unwrap()).unwrap();
    session_delete_sheet(1).unwrap();
    session_rename_sheet(0, "Sheet2").unwrap();
    let mut live = Workbook::from_snapshot(&session_snapshot().unwrap()).unwrap();
    let plan = casual_calc_transaction::restore::plan(&mut live, &saved);
    casual_calc_transaction::apply(&mut live, plan.op).unwrap();
    session_load_snapshot(&live.to_snapshot().unwrap()).unwrap();
    assert_eq!(session_sheet_names(), r#"["Sheet1","Sheet2"]"#);
    assert_eq!(session_cell_input(0, 0, 0), "=Sheet2!A1");
    assert_eq!(session_evaluate(0, "A1"), "17");
    check_book();
}
