//! Mutation and output-operation contract tests: batch atomicity, undo/redo
//! semantics, output policy, and permission gates.

use pdfree_automation::{AutomationSession, OpenOptions};
use pdfree_protocol::{EditOp, OP_SCHEMA_VERSION, OpBatch};
use std::path::{Path, PathBuf};
use std::time::Duration;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus")
        .join(name)
}

fn batch(operations: Vec<EditOp>) -> OpBatch {
    OpBatch {
        schema_version: OP_SCHEMA_VERSION,
        operations,
    }
}

fn note() -> EditOp {
    EditOp::AddNote {
        page: 1,
        x: 100.0,
        y: 100.0,
        text: "mutation test note".into(),
    }
}

/// Copy a fixture into a unique temp file and open it, so mutations never
/// touch the corpus.
fn open_copy(name: &str) -> (AutomationSession, PathBuf) {
    let dir = std::env::temp_dir().join(format!("pdfree-mutation-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let copy = dir.join(format!(
        "{}-{}",
        std::thread::current().name().unwrap_or("t"),
        name
    ));
    std::fs::copy(fixture(name), &copy).unwrap();
    let session = AutomationSession::open(OpenOptions {
        path: copy.clone(),
        password: None,
        timeout: Duration::from_secs(20),
        open_timeout: None,
    })
    .unwrap();
    (session, copy)
}

fn unique_output(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "pdfree-mutation-out-{}-{}",
        std::process::id(),
        name
    ));
    let _ = std::fs::remove_file(&path);
    path
}

fn reopen(path: &Path) -> AutomationSession {
    AutomationSession::open(OpenOptions {
        path: path.to_path_buf(),
        password: None,
        timeout: Duration::from_secs(20),
        open_timeout: None,
    })
    .unwrap()
}

#[test]
fn batch_ops_roundtrip_and_undo_redo_update_revision() {
    let (session, _copy) = open_copy("office.pdf");
    let before = session.info().unwrap().revision;

    let result = session
        .apply_ops(&batch(vec![
            note(),
            EditOp::RotatePages {
                pages: vec![1],
                degrees: 90,
            },
        ]))
        .unwrap();
    assert_eq!(
        result.revision,
        before + 1,
        "one batch is one revision step"
    );
    assert!(result.dirty);
    assert!(result.can_undo);
    assert_eq!(result.operation_count, 2);

    let undo = session.undo().unwrap();
    assert!(undo.can_redo);
    // Revisions are journal positions, not a monotonic counter: undo returns
    // to the pre-edit revision and redo re-advances to the edit's revision.
    assert_eq!(
        undo.revision, before,
        "undo returns to the pre-edit revision"
    );
    let redo = session.redo().unwrap();
    assert!(redo.can_undo);
    assert_eq!(
        redo.revision, result.revision,
        "redo restores the edit revision"
    );
}

#[test]
fn output_policy_rejects_collision_parent_missing_and_wrong_extension_before_work() {
    let (session, copy) = open_copy("office.pdf");
    let before_bytes = std::fs::read(&copy).unwrap();

    // Collision: the source file itself exists.
    let err = session.save_as(&copy).unwrap_err();
    assert_eq!(err.code(), "output_exists");

    // Missing parent.
    let missing_parent = std::env::temp_dir()
        .join(format!("pdfree-no-such-dir-{}", std::process::id()))
        .join("out.pdf");
    let err = session.save_as(&missing_parent).unwrap_err();
    assert_eq!(err.code(), "invalid_input");

    // Wrong extension.
    let wrong_ext = unique_output("wrongext.txt");
    let err = session.save_as(&wrong_ext).unwrap_err();
    assert_eq!(err.code(), "invalid_input");

    // Relative path.
    let err = session
        .save_as(&PathBuf::from("relative-output.pdf"))
        .unwrap_err();
    assert_eq!(err.code(), "invalid_input");

    assert_eq!(
        std::fs::read(&copy).unwrap(),
        before_bytes,
        "rejected outputs must not modify the source"
    );
}

#[test]
fn save_as_extract_and_split_create_expected_new_files() {
    let (session, _copy) = open_copy("mixed.pdf");
    session.apply_ops(&batch(vec![note()])).unwrap();

    // save-as persists the mutation; reopening proves the round trip.
    let saved = unique_output("saved.pdf");
    let result = session.save_as(&saved).unwrap();
    assert_eq!(result.action, "save_as");
    assert!(result.bytes > 0);
    let reopened = reopen(&saved);
    assert_eq!(reopened.info().unwrap().pages, 100);
    let annotations = reopened.annotations(Some(&[1])).unwrap();
    assert!(
        annotations
            .pages
            .iter()
            .flat_map(|page| &page.annotations)
            .any(|annotation| annotation.text.as_deref() == Some("mutation test note")),
        "the note survives the save-as round trip"
    );

    // extract pages 2-3 produces a two-page document with the redaction warning.
    let extracted = unique_output("extracted.pdf");
    let result = session.extract(&[2, 3], &extracted).unwrap();
    assert_eq!(result.action, "extract");
    assert!(
        result
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "not_secure_redaction"),
        "extract carries the not-secure-redaction warning"
    );
    let reopened = reopen(&extracted);
    assert_eq!(reopened.info().unwrap().pages, 2);

    // split after page 2 of a fresh mixed copy: first output pages 1-2,
    // second starts at 3.
    let (split_session, _copy2) = open_copy("mixed.pdf");
    let split_dir = std::env::temp_dir().join(format!("pdfree-split-out-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&split_dir);
    std::fs::create_dir_all(&split_dir).unwrap();
    let split = split_session.split(2, &split_dir).unwrap();
    assert_eq!(split.files.len(), 2);
    assert_eq!(split.files[0].pages, vec![1, 2]);
    assert_eq!(split.files[1].pages[0], 3);
    for file in &split.files {
        assert!(file.path.is_file(), "split output exists: {:?}", file.path);
        assert!(file.bytes > 0);
    }
    let _ = std::fs::remove_dir_all(&split_dir);
    let _ = std::fs::remove_file(&saved);
    let _ = std::fs::remove_file(&extracted);
}

#[test]
fn undo_redo_ops_are_session_history_only_and_cannot_mix_with_content_ops() {
    let (session, _copy) = open_copy("office.pdf");
    session.apply_ops(&batch(vec![note()])).unwrap();

    // A batch containing only undo performs undo.
    let undo_batch = session.apply_ops(&batch(vec![EditOp::Undo])).unwrap();
    assert!(undo_batch.can_redo);

    // A batch mixing undo with content is rejected before any mutation.
    let revision_before = session.info().unwrap().revision;
    let err = session
        .apply_ops(&batch(vec![EditOp::Undo, note()]))
        .unwrap_err();
    assert_eq!(err.code(), "invalid_input");
    assert_eq!(session.info().unwrap().revision, revision_before);
}

#[test]
fn permission_denied_operations_are_structured_and_do_not_write() {
    let dir = std::env::temp_dir().join(format!("pdfree-perm-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let copy = dir.join("restricted-copy.pdf");
    std::fs::copy(fixture("restricted-copy.pdf"), &copy).unwrap();
    let session = AutomationSession::open(OpenOptions {
        path: copy,
        password: Some("pdfree-test".into()),
        timeout: Duration::from_secs(20),
        open_timeout: None,
    })
    .unwrap();

    let target = unique_output("restricted-extract.pdf");
    let err = session.extract(&[1], &target).unwrap_err();
    assert_eq!(err.code(), "permission_denied");
    assert!(
        !target.exists(),
        "rejected extraction must not create the target"
    );
}

#[test]
fn rotation_requires_assembly_permission_shape() {
    // office.pdf is unencrypted and permits everything, so this exercises the
    // success path shape: rotate is an assembly operation that applies cleanly.
    let (session, _copy) = open_copy("office.pdf");
    let result = session
        .apply_ops(&batch(vec![EditOp::RotatePages {
            pages: vec![1],
            degrees: 90,
        }]))
        .unwrap();
    assert!(result.changed_pages.contains(&1));
}

#[test]
fn operations_apply_sequentially_at_current_revision() {
    let (session, _copy) = open_copy("office.pdf");
    let first = session.apply_ops(&batch(vec![note()])).unwrap();
    let second = session.apply_ops(&batch(vec![note()])).unwrap();
    assert_eq!(second.revision, first.revision + 1);
    assert!(second.can_undo);
}

#[test]
fn saving_in_place_refuses_to_erase_another_programs_change() {
    let (first, path) = open_copy("office.pdf");
    let second = reopen(&path);
    first.apply_ops(&batch(vec![note()])).unwrap();
    first.save().unwrap();
    let saved = std::fs::read(&path).unwrap();
    // The session that wrote the file can keep saving it.
    first.apply_ops(&batch(vec![note()])).unwrap();
    first.save().unwrap();
    let saved_again = std::fs::read(&path).unwrap();
    assert_ne!(saved, saved_again);

    second.apply_ops(&batch(vec![note()])).unwrap();
    let error = second.save().unwrap_err();
    assert_eq!(error.code(), "stale_revision");
    assert_eq!(std::fs::read(&path).unwrap(), saved_again);
    // Nothing is lost: the edit can still go to a new file.
    second.save_as(&unique_output("kept.pdf")).unwrap();
}

#[test]
fn a_rename_with_foreign_bytes_on_disk_is_refused_and_erases_nothing() {
    let (session, path) = open_copy("office.pdf");
    let name = path.file_name().unwrap().to_str().unwrap().to_owned();
    // Another program changes the file after it was opened.
    let mut bytes = std::fs::read(&path).unwrap();
    bytes.extend_from_slice(b"% foreign trailing bytes");
    std::fs::write(&path, &bytes).unwrap();

    // Even a rename to the name the file already has is refused: publishing
    // the session's bytes would erase the foreign ones, so the stale gate
    // rejects the operation before anything is dispatched — and crucially
    // the baseline is not re-read either, because a re-read would adopt the
    // foreign bytes as clean and let a later save erase them.
    let error = session.rename(&name).unwrap_err();
    assert_eq!(error.code(), "stale_revision");
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    session.apply_ops(&batch(vec![note()])).unwrap();
    let error = session.save().unwrap_err();
    assert_eq!(error.code(), "stale_revision");
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

#[test]
fn a_noop_rename_on_an_unchanged_file_still_allows_saving() {
    let (session, path) = open_copy("office.pdf");
    let name = path.file_name().unwrap().to_str().unwrap().to_owned();
    session.rename(&name).unwrap();
    session.apply_ops(&batch(vec![note()])).unwrap();
    session.save().unwrap();
}

#[test]
fn a_journaled_noop_rename_on_an_unchanged_file_still_allows_saving() {
    let (session, path) = open_copy("office.pdf");
    let original = std::fs::read(&path).unwrap();
    let name = path.file_name().unwrap().to_str().unwrap().to_owned();
    // An edit that is then undone leaves the document clean but journaled,
    // so the engine routes the rename through RenameAndSave — the path that
    // used to serialize and rewrite the bytes even when nothing moved. The
    // file is unchanged, so the gate passes and the engine reports
    // written=false: nothing is rewritten, and the open stamp stays in
    // place instead of being re-read.
    session.apply_ops(&batch(vec![note()])).unwrap();
    session.undo().unwrap();
    session.rename(&name).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), original);
    session.apply_ops(&batch(vec![note()])).unwrap();
    session.save().unwrap();
}

#[test]
fn a_journaled_rename_with_foreign_bytes_on_disk_is_refused() {
    let (session, path) = open_copy("office.pdf");
    let name = path.file_name().unwrap().to_str().unwrap().to_owned();
    session.apply_ops(&batch(vec![note()])).unwrap();
    session.undo().unwrap();

    // Another program changes the file after it was opened. Routed through
    // RenameAndSave or not, the stale gate fires before anything is
    // dispatched and the foreign bytes survive.
    let mut bytes = std::fs::read(&path).unwrap();
    bytes.extend_from_slice(b"% foreign trailing bytes");
    std::fs::write(&path, &bytes).unwrap();

    let error = session.rename(&name).unwrap_err();
    assert_eq!(error.code(), "stale_revision");
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

#[test]
fn rename_if_clean_refuses_a_dirty_document_and_the_session_survives() {
    let (session, path) = open_copy("office.pdf");
    let original = std::fs::read(&path).unwrap();
    let name = path.file_name().unwrap().to_str().unwrap().to_owned();
    session.apply_ops(&batch(vec![note()])).unwrap();

    // The refusal fires before anything is dispatched: no write touches the
    // file, and the session is not poisoned — the edit can still be saved
    // through the normal path afterwards.
    let error = session.rename_if_clean(&name).unwrap_err();
    assert_eq!(error.code(), "invalid_input");
    assert_eq!(std::fs::read(&path).unwrap(), original);
    session.save().unwrap();
    assert_ne!(std::fs::read(&path).unwrap(), original);
}

#[test]
fn rename_if_clean_renames_a_clean_document() {
    let (session, path) = open_copy("office.pdf");
    let name = unique_output("renamed-clean.pdf")
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    let result = session.rename_if_clean(&name).unwrap();
    assert!(result.output.ends_with(&name));
    assert!(!path.exists());
}

#[test]
fn a_rename_racing_an_edit_publishes_the_edit_only_when_it_landed_first() {
    // The dirty check inside rename_if_clean is serialized with every edit
    // under the session's request lock, so the outcome is always one of the
    // two legal orderings — never a rename that silently carries an edit the
    // caller was not told about. Drive the interleaving directly: edit on a
    // clone, rename on the original, in both orders.
    let (session, path) = open_copy("office.pdf");
    let clone = session.clone();
    let name = unique_output("raced.pdf")
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();

    // Edit first, rename second: the rename must refuse.
    clone.apply_ops(&batch(vec![note()])).unwrap();
    let error = session.rename_if_clean(&name).unwrap_err();
    assert_eq!(error.code(), "invalid_input");
    assert!(path.exists());
    session.undo().unwrap();

    // Rename first on the now-clean document, edit second: both succeed, and
    // the edit is not silently published anywhere — it lives only in the
    // session until saved.
    let result = session.rename_if_clean(&name).unwrap();
    assert!(result.output.exists());
    let published = std::fs::read(&result.output).unwrap();
    clone.apply_ops(&batch(vec![note()])).unwrap();
    assert_eq!(std::fs::read(&result.output).unwrap(), published);
}

#[test]
fn a_clean_save_with_foreign_bytes_on_disk_is_refused_and_erases_nothing() {
    let (session, path) = open_copy("office.pdf");
    // Another program changes the file after it was opened.
    let mut bytes = std::fs::read(&path).unwrap();
    bytes.extend_from_slice(b"% foreign trailing bytes");
    std::fs::write(&path, &bytes).unwrap();

    // Even with nothing in memory to publish, the save reports the divergence
    // rather than touching the file: the foreign bytes survive and the
    // baseline is never re-read, so they survive a later real edit too.
    let error = session.save().unwrap_err();
    assert_eq!(error.code(), "stale_revision");
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    session.apply_ops(&batch(vec![note()])).unwrap();
    let error = session.save().unwrap_err();
    assert_eq!(error.code(), "stale_revision");
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}
