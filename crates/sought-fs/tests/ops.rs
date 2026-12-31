use sought_fs::mock::MockMeta;
use sought_fs::{
    auto_rename_path, start_copy, start_copy_interactive, start_copy_to, start_copy_to_interactive,
    start_delete_interactive, start_move, start_move_interactive, start_move_to,
    start_paste_copy_interactive, ConflictResolution, EntryKind, FileConflict, FileEntry,
    FileOpKind, FileOpState, FileOperation, FileSystem, FsAction, FsError, LocalFs, MockFs,
    PermissionPrompt, PermissionResolution,
};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const OVER_CHUNK_SIZE: usize = 1024 * 1024 + 1;

#[test]
fn intra_fs_move_uses_fast_rename() {
    let fs = Arc::new(MockFs::new(true));
    fs.add_file("/src/hello.txt", b"hello".as_slice());
    fs.add_dir("/dst");

    let op = start_move(
        fs.clone(),
        fs.clone(),
        vec![PathBuf::from("/src/hello.txt")],
        PathBuf::from("/dst"),
    );
    let prog = op.wait();
    assert_eq!(prog.state, FileOpState::Completed);
    assert_eq!(fs.rename_calls(), 1);
    assert!(!fs.exists(Path::new("/src/hello.txt")));
    assert_eq!(
        fs.read_file_bytes(Path::new("/dst/hello.txt")).as_deref(),
        Some(b"hello".as_slice())
    );
}

#[test]
fn intra_fs_copy_recursive_and_collision_guard() {
    let fs = Arc::new(MockFs::new(true));
    fs.add_file("/src/sub/a.txt", b"alpha".as_slice());
    fs.add_dir("/dst");

    let op = start_copy(
        fs.clone(),
        fs.clone(),
        vec![PathBuf::from("/src")],
        PathBuf::from("/dst"),
    );
    let prog = op.wait();
    assert_eq!(prog.state, FileOpState::Completed);
    assert_eq!(prog.files_done, 1);
    assert_eq!(prog.bytes_done, 5);
    assert_eq!(
        fs.read_file_bytes(Path::new("/dst/src/sub/a.txt"))
            .as_deref(),
        Some(b"alpha".as_slice())
    );

    // Collision fails cleanly without overwriting.
    let op2 = start_copy(
        fs.clone(),
        fs.clone(),
        vec![PathBuf::from("/src")],
        PathBuf::from("/dst"),
    );
    assert!(matches!(op2.wait().state, FileOpState::Failed(_)));
}

#[test]
fn intra_fs_blocks_copy_into_self_descendant() {
    let fs = Arc::new(MockFs::new(true));
    fs.add_dir("/a/b");

    let op = start_copy(
        fs.clone(),
        fs.clone(),
        vec![PathBuf::from("/a")],
        PathBuf::from("/a/b"),
    );
    assert!(matches!(op.wait().state, FileOpState::Failed(_)));
}

#[test]
fn inter_fs_move_streams_and_removes_source() {
    let fs_a = Arc::new(MockFs::new(true));
    let fs_b = Arc::new(MockFs::new(true));
    fs_a.add_file("/doc.bin", vec![42u8; 1024]);
    fs_b.add_dir("/target");

    let op = start_move(
        fs_a.clone(),
        fs_b.clone(),
        vec![PathBuf::from("/doc.bin")],
        PathBuf::from("/target"),
    );
    let prog = op.wait();
    assert_eq!(prog.state, FileOpState::Completed);
    assert_eq!(fs_a.rename_calls(), 0);
    assert_eq!(prog.bytes_done, 1024);
    assert_eq!(prog.bytes_total, 1024);
    assert!(!fs_a.exists(Path::new("/doc.bin")));
    assert_eq!(
        fs_b.read_file_bytes(Path::new("/target/doc.bin"))
            .map(|v| v.len()),
        Some(1024)
    );
}

#[test]
fn local_fs_create_copy_move_and_collision() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let base = std::env::temp_dir().join(format!("sought-ops-test-{nonce}"));
    let src_dir = base.join("src");
    let dst_dir = base.join("dst");
    let fs = Arc::new(LocalFs);

    fs.create_dir(&base).unwrap();
    fs.create_dir(&src_dir).unwrap();
    fs.create_dir(&dst_dir).unwrap();

    let file = src_dir.join("note.txt");
    fs.create_file(&file).unwrap();
    assert!(fs.create_file(&file).is_err());

    let copied = start_copy(fs.clone(), fs.clone(), vec![file.clone()], dst_dir.clone()).wait();
    assert_eq!(copied.state, FileOpState::Completed);
    assert!(dst_dir.join("note.txt").exists());

    let collision = start_move(fs.clone(), fs.clone(), vec![file.clone()], dst_dir.clone()).wait();
    assert!(matches!(collision.state, FileOpState::Failed(_)));

    let _ = fs.remove_dir_all(&base);
}

#[test]
fn local_fs_try_copy_file_and_progress_bytes() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let base = std::env::temp_dir().join(format!("sought-fast-copy-test-{nonce}"));
    let src_dir = base.join("src");
    let dst_dir = base.join("dst");
    let fs = Arc::new(LocalFs);

    fs.create_dir(&base).unwrap();
    fs.create_dir(&src_dir).unwrap();
    fs.create_dir(&dst_dir).unwrap();

    let src_file = src_dir.join("data.bin");
    let payload = vec![0xABu8; 4096];
    std::fs::write(&src_file, &payload).unwrap();

    let direct_dest = dst_dir.join("direct.bin");
    assert_eq!(
        fs.try_copy_file(&src_file, &direct_dest).unwrap(),
        Some(4096)
    );
    assert_eq!(std::fs::read(&direct_dest).unwrap(), payload);

    let prog = start_copy(fs.clone(), fs.clone(), vec![src_file], dst_dir.clone()).wait();
    assert_eq!(prog.state, FileOpState::Completed);
    assert_eq!(prog.files_done, 1);
    assert_eq!(prog.bytes_done, 4096);
    assert_eq!(prog.bytes_total, 4096);
    assert_eq!(std::fs::read(dst_dir.join("data.bin")).unwrap(), payload);

    let _ = fs.remove_dir_all(&base);
}

fn wait_for_conflict(op: &FileOperation) -> FileConflict {
    let start = std::time::Instant::now();
    loop {
        let p = op.progress();
        if let Some(c) = p.conflict {
            return c;
        }
        if p.is_finished() {
            panic!("operation finished unexpectedly: {:?}", p.state);
        }
        if start.elapsed() > Duration::from_secs(2) {
            panic!("timed out waiting for conflict");
        }
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn auto_rename_increments_and_skips_existing() {
    let fs = MockFs::new(true);
    fs.add_file("/dst/report.txt", b"0".as_slice());
    assert_eq!(
        auto_rename_path(&fs, Path::new("/dst/report.txt"), false),
        PathBuf::from("/dst/report (1).txt")
    );

    fs.add_file("/dst/report (1).txt", b"1".as_slice());
    assert_eq!(
        auto_rename_path(&fs, Path::new("/dst/report.txt"), false),
        PathBuf::from("/dst/report (2).txt")
    );
    assert_eq!(
        auto_rename_path(&fs, Path::new("/dst/report (1).txt"), false),
        PathBuf::from("/dst/report (2).txt")
    );

    fs.add_file("/dst/README", b"r".as_slice());
    assert_eq!(
        auto_rename_path(&fs, Path::new("/dst/README"), false),
        PathBuf::from("/dst/README (1)")
    );

    fs.add_dir("/dst/my.folder");
    assert_eq!(
        auto_rename_path(&fs, Path::new("/dst/my.folder"), true),
        PathBuf::from("/dst/my.folder (1)")
    );
}

#[test]
fn interactive_copy_overwrite_skip_autorename_and_cancel() {
    let fs = Arc::new(MockFs::new(true));
    fs.add_file("/src/a.txt", b"new-a".as_slice());
    fs.add_file("/src/b.txt", b"new-b".as_slice());
    fs.add_file("/src/c.txt", b"new-c".as_slice());
    fs.add_file("/dst/a.txt", b"old-a".as_slice());
    fs.add_file("/dst/b.txt", b"old-b".as_slice());
    fs.add_file("/dst/c.txt", b"old-c".as_slice());

    let op = start_copy_interactive(
        fs.clone(),
        fs.clone(),
        vec![
            PathBuf::from("/src/a.txt"),
            PathBuf::from("/src/b.txt"),
            PathBuf::from("/src/c.txt"),
        ],
        PathBuf::from("/dst"),
    );

    let c1 = wait_for_conflict(&op);
    assert_eq!(c1.src.display_file_name(), "a.txt");
    op.resolve_conflict(ConflictResolution::Overwrite);

    let c2 = wait_for_conflict(&op);
    assert_eq!(c2.src.display_file_name(), "b.txt");
    op.resolve_conflict(ConflictResolution::Skip);

    let c3 = wait_for_conflict(&op);
    assert_eq!(c3.src.display_file_name(), "c.txt");
    op.resolve_conflict(ConflictResolution::AutoRename);

    let final_prog = op.wait();
    assert_eq!(final_prog.state, FileOpState::Completed);
    assert_eq!(
        fs.read_file_bytes(Path::new("/dst/a.txt")).as_deref(),
        Some(b"new-a".as_slice())
    );
    assert_eq!(
        fs.read_file_bytes(Path::new("/dst/b.txt")).as_deref(),
        Some(b"old-b".as_slice())
    );
    assert_eq!(
        fs.read_file_bytes(Path::new("/dst/c.txt")).as_deref(),
        Some(b"old-c".as_slice())
    );
    assert_eq!(
        fs.read_file_bytes(Path::new("/dst/c (1).txt")).as_deref(),
        Some(b"new-c".as_slice())
    );

    // OverwriteAll applies to all remaining conflicts without prompting again.
    fs.add_file("/src/d.txt", b"new-d".as_slice());
    fs.add_file("/dst/d.txt", b"old-d".as_slice());
    let op2 = start_copy_interactive(
        fs.clone(),
        fs.clone(),
        vec![PathBuf::from("/src/b.txt"), PathBuf::from("/src/d.txt")],
        PathBuf::from("/dst"),
    );
    let _ = wait_for_conflict(&op2);
    op2.resolve_conflict(ConflictResolution::OverwriteAll);
    assert_eq!(op2.wait().state, FileOpState::Completed);
    assert_eq!(
        fs.read_file_bytes(Path::new("/dst/b.txt")).as_deref(),
        Some(b"new-b".as_slice())
    );
    assert_eq!(
        fs.read_file_bytes(Path::new("/dst/d.txt")).as_deref(),
        Some(b"new-d".as_slice())
    );

    // SkipAll leaves everything untouched.
    fs.add_file("/src/e.txt", b"new-e".as_slice());
    fs.add_file("/dst/e.txt", b"old-e".as_slice());
    let op3 = start_copy_interactive(
        fs.clone(),
        fs.clone(),
        vec![PathBuf::from("/src/c.txt"), PathBuf::from("/src/e.txt")],
        PathBuf::from("/dst"),
    );
    let _ = wait_for_conflict(&op3);
    op3.resolve_conflict(ConflictResolution::SkipAll);
    assert_eq!(op3.wait().state, FileOpState::Completed);
    assert_eq!(
        fs.read_file_bytes(Path::new("/dst/c.txt")).as_deref(),
        Some(b"old-c".as_slice())
    );
    assert_eq!(
        fs.read_file_bytes(Path::new("/dst/e.txt")).as_deref(),
        Some(b"old-e".as_slice())
    );

    // Cancel aborts cleanly.
    let op4 = start_copy_interactive(
        fs.clone(),
        fs.clone(),
        vec![PathBuf::from("/src/e.txt")],
        PathBuf::from("/dst"),
    );
    let _ = wait_for_conflict(&op4);
    op4.resolve_conflict(ConflictResolution::Cancel);
    assert_eq!(op4.wait().state, FileOpState::Cancelled);
}

#[test]
fn exact_path_copy_and_rename_in_same_folder() {
    let fs = Arc::new(MockFs::new(true));
    fs.add_file("/dir/alpha.txt", b"hello".as_slice());
    fs.add_dir("/dir/sub");
    fs.add_file("/dir/sub/inner.txt", b"nested".as_slice());

    // Copy file to a new name in the same folder.
    let copy_op = start_copy_to(
        fs.clone(),
        fs.clone(),
        PathBuf::from("/dir/alpha.txt"),
        PathBuf::from("/dir/alpha_copy.txt"),
    );
    assert_eq!(copy_op.wait().state, FileOpState::Completed);
    assert_eq!(
        fs.read_file_bytes(Path::new("/dir/alpha.txt")).as_deref(),
        Some(b"hello".as_slice())
    );
    assert_eq!(
        fs.read_file_bytes(Path::new("/dir/alpha_copy.txt"))
            .as_deref(),
        Some(b"hello".as_slice())
    );

    // Copy directory to a new name in the same folder.
    let copy_dir_op = start_copy_to(
        fs.clone(),
        fs.clone(),
        PathBuf::from("/dir/sub"),
        PathBuf::from("/dir/sub_copy"),
    );
    assert_eq!(copy_dir_op.wait().state, FileOpState::Completed);
    assert_eq!(
        fs.read_file_bytes(Path::new("/dir/sub_copy/inner.txt"))
            .as_deref(),
        Some(b"nested".as_slice())
    );

    // Rename file in the same folder via try_rename.
    let rename_op = start_move_to(
        fs.clone(),
        fs.clone(),
        PathBuf::from("/dir/alpha_copy.txt"),
        PathBuf::from("/dir/beta.txt"),
    );
    assert_eq!(rename_op.wait().state, FileOpState::Completed);
    assert!(!fs.exists(Path::new("/dir/alpha_copy.txt")));
    assert_eq!(
        fs.read_file_bytes(Path::new("/dir/beta.txt")).as_deref(),
        Some(b"hello".as_slice())
    );

    // Interactive copy-to collision supports Overwrite without losing source.
    fs.add_file("/dir/existing.txt", b"old".as_slice());
    let conflict_op = start_copy_to_interactive(
        fs.clone(),
        fs.clone(),
        PathBuf::from("/dir/alpha.txt"),
        PathBuf::from("/dir/existing.txt"),
    );
    let conflict = wait_for_conflict(&conflict_op);
    assert_eq!(conflict.dst.display_file_name(), "existing.txt");
    conflict_op.resolve_conflict(ConflictResolution::Overwrite);
    assert_eq!(conflict_op.wait().state, FileOpState::Completed);
    assert_eq!(
        fs.read_file_bytes(Path::new("/dir/existing.txt"))
            .as_deref(),
        Some(b"hello".as_slice())
    );

    // Copying/moving to the exact same path fails instead of deleting source.
    let same_op = start_copy_to(
        fs.clone(),
        fs.clone(),
        PathBuf::from("/dir/alpha.txt"),
        PathBuf::from("/dir/alpha.txt"),
    );
    assert!(matches!(same_op.wait().state, FileOpState::Failed(_)));
    assert_eq!(
        fs.read_file_bytes(Path::new("/dir/alpha.txt")).as_deref(),
        Some(b"hello".as_slice())
    );
}

#[test]
fn paste_copy_auto_renames_same_dir_using_conflict_numbering() {
    let fs = Arc::new(MockFs::new(true));
    fs.add_file("/dir/note.txt", b"hello".as_slice());
    fs.add_dir("/dir/sub");
    fs.add_file("/dir/sub/inner.txt", b"inside".as_slice());

    let op1 = start_paste_copy_interactive(
        fs.clone(),
        fs.clone(),
        vec![PathBuf::from("/dir/note.txt")],
        PathBuf::from("/dir"),
    );
    assert_eq!(op1.wait().state, FileOpState::Completed);
    assert_eq!(
        fs.read_file_bytes(Path::new("/dir/note (1).txt"))
            .as_deref(),
        Some(b"hello".as_slice())
    );

    let op2 = start_paste_copy_interactive(
        fs.clone(),
        fs.clone(),
        vec![PathBuf::from("/dir/note.txt")],
        PathBuf::from("/dir"),
    );
    assert_eq!(op2.wait().state, FileOpState::Completed);
    assert_eq!(
        fs.read_file_bytes(Path::new("/dir/note (2).txt"))
            .as_deref(),
        Some(b"hello".as_slice())
    );

    // Same-dir folder paste creates "sub (1)" instead of merging into itself.
    let op_dir = start_paste_copy_interactive(
        fs.clone(),
        fs.clone(),
        vec![PathBuf::from("/dir/sub")],
        PathBuf::from("/dir"),
    );
    assert_eq!(op_dir.wait().state, FileOpState::Completed);
    assert_eq!(
        fs.read_file_bytes(Path::new("/dir/sub (1)/inner.txt"))
            .as_deref(),
        Some(b"inside".as_slice())
    );
}

#[test]
fn paste_copy_prompts_conflict_for_different_dir_and_inter_fs() {
    let fs = Arc::new(MockFs::new(true));
    fs.add_file("/src/note.txt", b"new".as_slice());
    fs.add_file("/dst/note.txt", b"old".as_slice());

    let op = start_paste_copy_interactive(
        fs.clone(),
        fs.clone(),
        vec![PathBuf::from("/src/note.txt")],
        PathBuf::from("/dst"),
    );
    let conflict = wait_for_conflict(&op);
    assert_eq!(conflict.dst.display_file_name(), "note.txt");
    op.resolve_conflict(ConflictResolution::Overwrite);
    assert_eq!(op.wait().state, FileOpState::Completed);
    assert_eq!(
        fs.read_file_bytes(Path::new("/dst/note.txt")).as_deref(),
        Some(b"new".as_slice())
    );

    // Inter-FS paste never assumes same parent even if path strings match.
    let fs_a = Arc::new(MockFs::new(true));
    let fs_b = Arc::new(MockFs::new(true));
    fs_a.add_file("/dir/doc.txt", b"from-a".as_slice());
    fs_b.add_file("/dir/doc.txt", b"from-b".as_slice());

    let inter_op = start_paste_copy_interactive(
        fs_a.clone(),
        fs_b.clone(),
        vec![PathBuf::from("/dir/doc.txt")],
        PathBuf::from("/dir"),
    );
    let inter_conflict = wait_for_conflict(&inter_op);
    assert_eq!(inter_conflict.dst.display_file_name(), "doc.txt");
    inter_op.resolve_conflict(ConflictResolution::Skip);
    assert_eq!(inter_op.wait().state, FileOpState::Completed);
    assert_eq!(
        fs_b.read_file_bytes(Path::new("/dir/doc.txt")).as_deref(),
        Some(b"from-b".as_slice())
    );
}

#[test]
fn overwrite_older_respects_modification_time() {
    let older = UNIX_EPOCH + Duration::from_secs(1_000);
    let newer = UNIX_EPOCH + Duration::from_secs(2_000);

    let fs = Arc::new(MockFs::new(true));
    fs.add_file_with_meta(
        "/src/replace.txt",
        b"new-content".as_slice(),
        MockMeta {
            modified: Some(newer),
            ..Default::default()
        },
    );
    fs.add_file_with_meta(
        "/dst/replace.txt",
        b"old-content".as_slice(),
        MockMeta {
            modified: Some(older),
            ..Default::default()
        },
    );
    fs.add_file_with_meta(
        "/src/keep.txt",
        b"older-src".as_slice(),
        MockMeta {
            modified: Some(older),
            ..Default::default()
        },
    );
    fs.add_file_with_meta(
        "/dst/keep.txt",
        b"newer-dst".as_slice(),
        MockMeta {
            modified: Some(newer),
            ..Default::default()
        },
    );

    let op = start_copy_interactive(
        fs.clone(),
        fs.clone(),
        vec![
            PathBuf::from("/src/replace.txt"),
            PathBuf::from("/src/keep.txt"),
        ],
        PathBuf::from("/dst"),
    );
    let c1 = wait_for_conflict(&op);
    assert_eq!(c1.src.display_file_name(), "replace.txt");
    op.resolve_conflict(ConflictResolution::OverwriteOlder);

    let c2 = wait_for_conflict(&op);
    assert_eq!(c2.src.display_file_name(), "keep.txt");
    op.resolve_conflict(ConflictResolution::OverwriteOlder);

    assert_eq!(op.wait().state, FileOpState::Completed);
    assert_eq!(
        fs.read_file_bytes(Path::new("/dst/replace.txt"))
            .as_deref(),
        Some(b"new-content".as_slice())
    );
    assert_eq!(
        fs.read_file_bytes(Path::new("/dst/keep.txt")).as_deref(),
        Some(b"newer-dst".as_slice())
    );
}

fn wait_for_permission_prompt(op: &FileOperation) -> PermissionPrompt {
    for _ in 0..200 {
        let p = op.progress();
        if let Some(prompt) = p.permission_prompt {
            return prompt;
        }
        assert!(
            !p.is_finished(),
            "op finished before permission prompt: {:?}",
            p.state
        );
        thread::sleep(Duration::from_millis(5));
    }
    panic!("timed out waiting for permission prompt");
}

#[test]
fn copy_permission_elevate_single_prompts_again_for_next_file() {
    let fs = Arc::new(MockFs::new(true));
    fs.add_file("/src/a.txt", b"aaa".as_slice());
    fs.add_file("/src/b.txt", b"bbb".as_slice());
    fs.add_dir("/dst");
    fs.deny_write("/dst");
    let elevated = fs.bypass_permissions_clone();

    let op = start_copy_interactive(
        fs.clone(),
        fs.clone(),
        vec![PathBuf::from("/src/a.txt"), PathBuf::from("/src/b.txt")],
        PathBuf::from("/dst"),
    );

    let p1 = wait_for_permission_prompt(&op);
    assert_eq!(p1.action, FsAction::CreateWrite);
    assert_eq!(p1.path, PathBuf::from("/dst/a.txt"));
    assert!(op.resolve_permission_for(p1.id, PermissionResolution::ElevateSingle(elevated.clone())));

    let p2 = wait_for_permission_prompt(&op);
    assert_eq!(p2.path, PathBuf::from("/dst/b.txt"));
    assert!(op.resolve_permission_for(p2.id, PermissionResolution::Skip));

    assert_eq!(op.wait().state, FileOpState::Completed);
    assert_eq!(
        fs.read_file_bytes(Path::new("/dst/a.txt")).as_deref(),
        Some(b"aaa".as_slice())
    );
    assert!(!fs.exists(Path::new("/dst/b.txt")));
}

#[test]
fn copy_permission_elevate_all_for_op_completes_without_reprompt() {
    let fs = Arc::new(MockFs::new(true));
    fs.add_file("/src/a.txt", b"aaa".as_slice());
    fs.add_file("/src/b.txt", b"bbb".as_slice());
    fs.add_dir("/dst");
    fs.deny_write("/dst");
    let elevated = fs.bypass_permissions_clone();

    let op = start_copy_interactive(
        fs.clone(),
        fs.clone(),
        vec![PathBuf::from("/src/a.txt"), PathBuf::from("/src/b.txt")],
        PathBuf::from("/dst"),
    );

    let p1 = wait_for_permission_prompt(&op);
    assert!(op.resolve_permission_for(p1.id, PermissionResolution::ElevateAllForOp(elevated)));

    assert_eq!(op.wait().state, FileOpState::Completed);
    assert_eq!(
        fs.read_file_bytes(Path::new("/dst/a.txt")).as_deref(),
        Some(b"aaa".as_slice())
    );
    assert_eq!(
        fs.read_file_bytes(Path::new("/dst/b.txt")).as_deref(),
        Some(b"bbb".as_slice())
    );
}

#[test]
fn move_permission_skip_preserves_source() {
    let fs = Arc::new(MockFs::new(false));
    fs.add_file("/src/keep.txt", b"keep".as_slice());
    fs.add_dir("/dst");
    fs.deny_write("/dst");

    let op = start_move_interactive(
        fs.clone(),
        fs.clone(),
        vec![PathBuf::from("/src/keep.txt")],
        PathBuf::from("/dst"),
    );

    let p = wait_for_permission_prompt(&op);
    assert!(op.resolve_permission_for(p.id, PermissionResolution::Skip));

    assert_eq!(op.wait().state, FileOpState::Completed);
    assert!(fs.exists(Path::new("/src/keep.txt")));
    assert!(!fs.exists(Path::new("/dst/keep.txt")));
}

#[test]
fn delete_interactive_pauses_and_elevates() {
    let fs = Arc::new(MockFs::new(true));
    fs.add_file("/protected/a.txt", b"a".as_slice());
    fs.add_file("/protected/b.txt", b"b".as_slice());
    fs.deny_delete("/protected/a.txt");
    let elevated = fs.bypass_permissions_clone();

    let op = start_delete_interactive(
        fs.clone(),
        vec![
            PathBuf::from("/protected/a.txt"),
            PathBuf::from("/protected/b.txt"),
        ],
    );

    let p = wait_for_permission_prompt(&op);
    assert_eq!(p.op_kind, FileOpKind::Delete);
    assert_eq!(p.path, PathBuf::from("/protected/a.txt"));
    assert!(op.resolve_permission_for(p.id, PermissionResolution::ElevateSingle(elevated)));

    assert_eq!(op.wait().state, FileOpState::Completed);
    assert!(!fs.exists(Path::new("/protected/a.txt")));
    assert!(!fs.exists(Path::new("/protected/b.txt")));
}

#[test]
fn streaming_copy_preserves_unix_mode_bits() {
    let fs = Arc::new(MockFs::new(true));
    fs.add_file("/src/script.sh", b"#!/bin/sh\necho hi\n".as_slice());
    fs.set_mock_mode("/src/script.sh", 0o755);
    fs.add_dir("/dst");

    let op = start_copy(
        fs.clone(),
        fs.clone(),
        vec![PathBuf::from("/src/script.sh")],
        PathBuf::from("/dst"),
    );

    assert_eq!(op.wait().state, FileOpState::Completed);
    assert_eq!(fs.get_mode(Path::new("/dst/script.sh")), Some(0o755));
}

struct FailingWriteFs {
    inner: Arc<MockFs>,
    on_write: Option<Arc<dyn Fn() + Send + Sync>>,
    fail_write: bool,
}

struct FailingWriter {
    on_write: Option<Arc<dyn Fn() + Send + Sync>>,
    fail_write: bool,
}

impl Write for FailingWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if let Some(cb) = &self.on_write {
            cb();
        }
        if self.fail_write {
            Err(std::io::Error::other("simulated disk full"))
        } else {
            Ok(buf.len())
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl FileSystem for FailingWriteFs {
    fn read_directory(&self, path: &Path) -> Result<Vec<FileEntry>, FsError> {
        self.inner.read_directory(path)
    }
    fn read_directory_unsorted(&self, path: &Path) -> Result<Vec<FileEntry>, FsError> {
        self.inner.read_directory_unsorted(path)
    }
    fn exists(&self, path: &Path) -> bool {
        self.inner.exists(path)
    }
    fn is_dir(&self, path: &Path) -> bool {
        self.inner.is_dir(path)
    }
    fn stat_entry(&self, path: &Path) -> Result<FileEntry, FsError> {
        self.inner.stat_entry(path)
    }
    fn file_size(&self, path: &Path) -> Result<u64, FsError> {
        self.inner.file_size(path)
    }
    fn create_dir(&self, path: &Path) -> Result<(), FsError> {
        self.inner.create_dir(path)
    }
    fn create_file(&self, path: &Path) -> Result<(), FsError> {
        self.inner.create_file(path)
    }
    fn open_read(&self, path: &Path) -> Result<Box<dyn Read + Send>, FsError> {
        self.inner.open_read(path)
    }
    fn create_write(&self, path: &Path) -> Result<Box<dyn Write + Send>, FsError> {
        let _ = self.inner.create_write(path)?;
        Ok(Box::new(FailingWriter {
            on_write: self.on_write.clone(),
            fail_write: self.fail_write,
        }))
    }
    fn remove_file(&self, path: &Path) -> Result<(), FsError> {
        self.inner.remove_file(path)
    }
    fn remove_dir_all(&self, path: &Path) -> Result<(), FsError> {
        self.inner.remove_dir_all(path)
    }
    fn try_rename(&self, src: &Path, dest: &Path) -> Result<bool, FsError> {
        self.inner.try_rename(src, dest)
    }
    fn set_permissions(&self, path: &Path, mode: u32) -> Result<(), FsError> {
        self.inner.set_permissions(path, mode)
    }
    fn get_mode(&self, path: &Path) -> Option<u32> {
        self.inner.get_mode(path)
    }
    fn canonicalize(&self, path: &Path) -> Option<PathBuf> {
        self.inner.canonicalize(path)
    }
}

fn dst_file_names(fs: &MockFs, dir: &str) -> Vec<String> {
    fs.read_directory(Path::new(dir))
        .unwrap()
        .into_iter()
        .filter(|e| e.kind != EntryKind::Parent)
        .map(|e| e.display_file_name())
        .collect()
}

#[test]
fn overwrite_source_read_denied_skip_preserves_destination() {
    let fs = Arc::new(MockFs::new(true));
    fs.add_file("/src/a.txt", b"new-content".as_slice());
    fs.add_file("/dst/a.txt", b"original".as_slice());
    fs.deny_read("/src/a.txt");
    fs.deny_write("/dst");
    fs.deny_delete("/dst/a.txt");

    let op = start_copy_interactive(
        fs.clone(),
        fs.clone(),
        vec![PathBuf::from("/src/a.txt")],
        PathBuf::from("/dst"),
    );

    let _conflict = wait_for_conflict(&op);
    op.resolve_conflict(ConflictResolution::Overwrite);

    let prompt = wait_for_permission_prompt(&op);
    assert_eq!(prompt.action, FsAction::OpenRead);
    assert_eq!(prompt.path, PathBuf::from("/src/a.txt"));
    assert!(op.resolve_permission_for(prompt.id, PermissionResolution::Skip));

    let prog = op.wait();
    assert_eq!(prog.state, FileOpState::Completed);
    assert_eq!(prog.files_done, 0);
    assert_eq!(
        fs.read_file_bytes(Path::new("/dst/a.txt")).as_deref(),
        Some(b"original".as_slice())
    );
    assert_eq!(dst_file_names(&fs, "/dst"), vec!["a.txt"]);
}

#[test]
fn overwrite_source_read_denied_cancel_preserves_destination() {
    let fs = Arc::new(MockFs::new(true));
    fs.add_file("/src/a.txt", b"new-content".as_slice());
    fs.add_file("/dst/a.txt", b"original".as_slice());
    fs.deny_read("/src/a.txt");
    fs.deny_write("/dst");
    fs.deny_delete("/dst/a.txt");

    let op = start_copy_interactive(
        fs.clone(),
        fs.clone(),
        vec![PathBuf::from("/src/a.txt")],
        PathBuf::from("/dst"),
    );

    let _conflict = wait_for_conflict(&op);
    op.resolve_conflict(ConflictResolution::Overwrite);

    let prompt = wait_for_permission_prompt(&op);
    assert_eq!(prompt.action, FsAction::OpenRead);
    assert_eq!(prompt.path, PathBuf::from("/src/a.txt"));
    assert!(op.resolve_permission_for(prompt.id, PermissionResolution::Cancel));

    let prog = op.wait();
    assert_eq!(prog.state, FileOpState::Cancelled);
    assert_eq!(prog.files_done, 0);
    assert_eq!(
        fs.read_file_bytes(Path::new("/dst/a.txt")).as_deref(),
        Some(b"original".as_slice())
    );
    assert_eq!(dst_file_names(&fs, "/dst"), vec!["a.txt"]);
}

#[test]
fn elevated_overwrite_write_failure_preserves_destination_and_cleans_stage() {
    let fs = Arc::new(MockFs::new(true));
    fs.add_file("/src/a.txt", b"new-content".as_slice());
    fs.add_file("/dst/a.txt", b"original".as_slice());
    fs.deny_write("/dst");
    fs.deny_delete("/dst/a.txt");
    let failing_elev = Arc::new(FailingWriteFs {
        inner: fs.bypass_permissions_clone(),
        on_write: None,
        fail_write: true,
    });

    let op = start_copy_interactive(
        fs.clone(),
        fs.clone(),
        vec![PathBuf::from("/src/a.txt")],
        PathBuf::from("/dst"),
    );

    let _conflict = wait_for_conflict(&op);
    op.resolve_conflict(ConflictResolution::Overwrite);

    let prompt = wait_for_permission_prompt(&op);
    assert_eq!(prompt.action, FsAction::Overwrite);
    assert_eq!(prompt.path, PathBuf::from("/dst/a.txt"));
    assert!(op.resolve_permission_for(prompt.id, PermissionResolution::ElevateSingle(failing_elev)));

    let prog = op.wait();
    assert!(
        matches!(prog.state, FileOpState::Failed(ref msg) if msg.contains("Write failed")),
        "expected write failure, got {:?}",
        prog.state
    );
    assert_eq!(prog.files_done, 0);
    assert_eq!(
        fs.read_file_bytes(Path::new("/dst/a.txt")).as_deref(),
        Some(b"original".as_slice())
    );
    assert_eq!(dst_file_names(&fs, "/dst"), vec!["a.txt"]);
}

#[test]
fn elevated_overwrite_cancel_after_approval_preserves_destination_and_cleans_stage() {
    let fs = Arc::new(MockFs::new(true));
    // Larger than CHUNK_SIZE so cancellation triggers on the next loop iteration.
    fs.add_file("/src/a.txt", vec![b'x'; OVER_CHUNK_SIZE]);
    fs.add_file("/dst/a.txt", b"original".as_slice());
    fs.deny_write("/dst");
    fs.deny_delete("/dst/a.txt");

    let op = start_copy_interactive(
        fs.clone(),
        fs.clone(),
        vec![PathBuf::from("/src/a.txt")],
        PathBuf::from("/dst"),
    );

    let op_for_cb = op.clone();
    let cancelling_elev = Arc::new(FailingWriteFs {
        inner: fs.bypass_permissions_clone(),
        on_write: Some(Arc::new(move || {
            op_for_cb.cancel();
        })),
        fail_write: false,
    });

    let _conflict = wait_for_conflict(&op);
    op.resolve_conflict(ConflictResolution::Overwrite);

    let prompt = wait_for_permission_prompt(&op);
    assert_eq!(prompt.action, FsAction::Overwrite);
    assert_eq!(prompt.path, PathBuf::from("/dst/a.txt"));
    assert!(op.resolve_permission_for(prompt.id, PermissionResolution::ElevateSingle(cancelling_elev)));

    let prog = op.wait();
    assert_eq!(prog.state, FileOpState::Cancelled);
    assert_eq!(prog.files_done, 0);
    assert_eq!(
        fs.read_file_bytes(Path::new("/dst/a.txt")).as_deref(),
        Some(b"original".as_slice())
    );
    assert_eq!(dst_file_names(&fs, "/dst"), vec!["a.txt"]);
}

#[test]
fn elevated_overwrite_single_commits_staged_replacement() {
    let fs = Arc::new(MockFs::new(true));
    fs.add_file("/src/a.txt", b"new-content".as_slice());
    fs.set_mock_mode("/src/a.txt", 0o755);
    fs.add_file("/dst/a.txt", b"original".as_slice());
    fs.deny_write("/dst");
    fs.deny_delete("/dst/a.txt");
    let elevated = fs.bypass_permissions_clone();

    let op = start_copy_interactive(
        fs.clone(),
        fs.clone(),
        vec![PathBuf::from("/src/a.txt")],
        PathBuf::from("/dst"),
    );

    let _conflict = wait_for_conflict(&op);
    op.resolve_conflict(ConflictResolution::Overwrite);

    let prompt = wait_for_permission_prompt(&op);
    assert_eq!(prompt.action, FsAction::Overwrite);
    assert_eq!(prompt.path, PathBuf::from("/dst/a.txt"));
    assert!(op.resolve_permission_for(prompt.id, PermissionResolution::ElevateSingle(elevated)));

    let prog = op.wait();
    assert_eq!(prog.state, FileOpState::Completed);
    assert_eq!(prog.files_done, 1);
    assert_eq!(
        fs.read_file_bytes(Path::new("/dst/a.txt")).as_deref(),
        Some(b"new-content".as_slice())
    );
    assert_eq!(fs.get_mode(Path::new("/dst/a.txt")), Some(0o755));
    assert_eq!(dst_file_names(&fs, "/dst"), vec!["a.txt"]);
}

#[test]
fn move_overwrite_rename_denied_skip_preserves_destination() {
    let fs = Arc::new(MockFs::new(true));
    fs.add_file("/src/a.txt", b"new-content".as_slice());
    fs.add_file("/dst/a.txt", b"original".as_slice());
    fs.deny_delete("/src/a.txt");

    let op = start_move_interactive(
        fs.clone(),
        fs.clone(),
        vec![PathBuf::from("/src/a.txt")],
        PathBuf::from("/dst"),
    );

    let _conflict = wait_for_conflict(&op);
    op.resolve_conflict(ConflictResolution::Overwrite);

    let prompt = wait_for_permission_prompt(&op);
    assert_eq!(prompt.action, FsAction::Rename);
    assert!(op.resolve_permission_for(prompt.id, PermissionResolution::Skip));

    let prog = op.wait();
    assert_eq!(prog.state, FileOpState::Completed);
    assert_eq!(prog.files_done, 0);
    assert_eq!(
        fs.read_file_bytes(Path::new("/src/a.txt")).as_deref(),
        Some(b"new-content".as_slice())
    );
    assert_eq!(
        fs.read_file_bytes(Path::new("/dst/a.txt")).as_deref(),
        Some(b"original".as_slice())
    );
}

#[test]
fn move_overwrite_file_over_file_replaces_via_rename() {
    let fs = Arc::new(MockFs::new(true));
    fs.add_file("/src/a.txt", b"new-content".as_slice());
    fs.add_file("/dst/a.txt", b"original".as_slice());

    let op = start_move_interactive(
        fs.clone(),
        fs.clone(),
        vec![PathBuf::from("/src/a.txt")],
        PathBuf::from("/dst"),
    );

    let _conflict = wait_for_conflict(&op);
    op.resolve_conflict(ConflictResolution::Overwrite);

    let prog = op.wait();
    assert_eq!(prog.state, FileOpState::Completed);
    assert_eq!(prog.files_done, 1);
    assert_eq!(fs.rename_calls(), 1);
    assert!(!fs.exists(Path::new("/src/a.txt")));
    assert_eq!(
        fs.read_file_bytes(Path::new("/dst/a.txt")).as_deref(),
        Some(b"new-content".as_slice())
    );
}

struct RollbackFaultFs {
    inner: Arc<MockFs>,
    fail_rename_to: Option<PathBuf>,
    fail_create_dir: Option<PathBuf>,
}

impl FileSystem for RollbackFaultFs {
    fn read_directory(&self, path: &Path) -> Result<Vec<FileEntry>, FsError> {
        self.inner.read_directory(path)
    }
    fn read_directory_unsorted(&self, path: &Path) -> Result<Vec<FileEntry>, FsError> {
        self.inner.read_directory_unsorted(path)
    }
    fn exists(&self, path: &Path) -> bool {
        self.inner.exists(path)
    }
    fn is_dir(&self, path: &Path) -> bool {
        self.inner.is_dir(path)
    }
    fn stat_entry(&self, path: &Path) -> Result<FileEntry, FsError> {
        self.inner.stat_entry(path)
    }
    fn file_size(&self, path: &Path) -> Result<u64, FsError> {
        self.inner.file_size(path)
    }
    fn create_dir(&self, path: &Path) -> Result<(), FsError> {
        if self.fail_create_dir.as_deref() == Some(path) {
            return Err(FsError::Other("simulated mkdir failure".into()));
        }
        self.inner.create_dir(path)
    }
    fn create_file(&self, path: &Path) -> Result<(), FsError> {
        self.inner.create_file(path)
    }
    fn open_read(&self, path: &Path) -> Result<Box<dyn Read + Send>, FsError> {
        self.inner.open_read(path)
    }
    fn create_write(&self, path: &Path) -> Result<Box<dyn Write + Send>, FsError> {
        self.inner.create_write(path)
    }
    fn remove_file(&self, path: &Path) -> Result<(), FsError> {
        self.inner.remove_file(path)
    }
    fn remove_dir_all(&self, path: &Path) -> Result<(), FsError> {
        self.inner.remove_dir_all(path)
    }
    fn try_rename(&self, src: &Path, dest: &Path) -> Result<bool, FsError> {
        if self.fail_rename_to.as_deref() == Some(dest)
            && !src
                .file_name()
                .is_some_and(|n| n.to_string_lossy().contains(".sought-tmp-"))
        {
            return Err(FsError::Other("unexpected non-staging rename failure".into()));
        }
        if self.fail_rename_to.as_deref() == Some(dest)
            && self.inner.exists(src)
            && !self.inner.is_dir(src)
        {
            return Err(FsError::Other("simulated commit rename failure".into()));
        }
        self.inner.try_rename(src, dest)
    }
    fn set_permissions(&self, path: &Path, mode: u32) -> Result<(), FsError> {
        self.inner.set_permissions(path, mode)
    }
    fn get_mode(&self, path: &Path) -> Option<u32> {
        self.inner.get_mode(path)
    }
    fn canonicalize(&self, path: &Path) -> Option<PathBuf> {
        self.inner.canonicalize(path)
    }
}

#[test]
fn copy_file_over_dir_rollback_on_commit_rename_failure() {
    let inner = Arc::new(MockFs::new(true));
    inner.add_file("/src/item", b"new-file".as_slice());
    inner.add_dir("/dst/item");
    inner.add_file("/dst/item/keep.txt", b"keep-me".as_slice());

    let fs = Arc::new(RollbackFaultFs {
        inner: inner.clone(),
        fail_rename_to: Some(PathBuf::from("/dst/item")),
        fail_create_dir: None,
    });

    let op = start_copy_interactive(
        fs.clone(),
        fs.clone(),
        vec![PathBuf::from("/src/item")],
        PathBuf::from("/dst"),
    );

    let _conflict = wait_for_conflict(&op);
    op.resolve_conflict(ConflictResolution::Overwrite);

    let prog = op.wait();
    assert!(
        matches!(prog.state, FileOpState::Failed(ref msg) if msg.contains("simulated commit rename failure")),
        "expected commit rename failure, got {:?}",
        prog.state
    );
    assert!(inner.is_dir(Path::new("/dst/item")));
    assert_eq!(
        inner
            .read_file_bytes(Path::new("/dst/item/keep.txt"))
            .as_deref(),
        Some(b"keep-me".as_slice())
    );
    assert_eq!(dst_file_names(&inner, "/dst"), vec!["item"]);
}

#[test]
fn copy_dir_over_file_rollback_on_create_dir_failure() {
    let inner = Arc::new(MockFs::new(true));
    inner.add_dir("/src/item");
    inner.add_file("/src/item/child.txt", b"child".as_slice());
    inner.add_file("/dst/item", b"original-file".as_slice());

    let fs = Arc::new(RollbackFaultFs {
        inner: inner.clone(),
        fail_rename_to: None,
        fail_create_dir: Some(PathBuf::from("/dst/item")),
    });

    let op = start_copy_interactive(
        fs.clone(),
        fs.clone(),
        vec![PathBuf::from("/src/item")],
        PathBuf::from("/dst"),
    );

    let _conflict = wait_for_conflict(&op);
    op.resolve_conflict(ConflictResolution::Overwrite);

    let prog = op.wait();
    assert!(
        matches!(prog.state, FileOpState::Failed(ref msg) if msg.contains("simulated mkdir failure")),
        "expected mkdir failure, got {:?}",
        prog.state
    );
    assert!(!inner.is_dir(Path::new("/dst/item")));
    assert_eq!(
        inner.read_file_bytes(Path::new("/dst/item")).as_deref(),
        Some(b"original-file".as_slice())
    );
    assert_eq!(dst_file_names(&inner, "/dst"), vec!["item"]);
}

#[test]
fn resolve_permission_for_rejects_stale_prompt_id() {
    let fs = Arc::new(MockFs::new(true));
    fs.add_file("/protected/a.txt", b"a".as_slice());
    fs.add_file("/protected/b.txt", b"b".as_slice());
    fs.deny_delete("/protected/a.txt");
    fs.deny_delete("/protected/b.txt");
    let elevated = fs.bypass_permissions_clone();

    let op = start_delete_interactive(
        fs.clone(),
        vec![
            PathBuf::from("/protected/a.txt"),
            PathBuf::from("/protected/b.txt"),
        ],
    );

    let p1 = wait_for_permission_prompt(&op);
    assert!(!op.resolve_permission_for(p1.id + 999, PermissionResolution::Skip));
    // Prompt #1 must still be active after the stale resolution was rejected.
    assert_eq!(op.progress().permission_prompt.as_ref().map(|p| p.id), Some(p1.id));

    assert!(op.resolve_permission_for(p1.id, PermissionResolution::Skip));
    let p2 = wait_for_permission_prompt(&op);
    assert_ne!(p2.id, p1.id);
    // Reusing prompt #1's ID must be rejected now that prompt #2 is active.
    assert!(!op.resolve_permission_for(
        p1.id,
        PermissionResolution::ElevateSingle(elevated.clone())
    ));
    assert_eq!(op.progress().permission_prompt.as_ref().map(|p| p.id), Some(p2.id));

    assert!(op.resolve_permission_for(p2.id, PermissionResolution::ElevateSingle(elevated)));
    assert_eq!(op.wait().state, FileOpState::Completed);
    assert!(fs.exists(Path::new("/protected/a.txt")));
    assert!(!fs.exists(Path::new("/protected/b.txt")));
}

#[test]
fn copy_folder_with_unreadable_child_dir_prompts_and_elevates() {
    let fs = Arc::new(MockFs::new(true));
    fs.add_file("/src/readable.txt", b"hello".as_slice());
    fs.add_file("/src/secret/hidden.txt", b"secret".as_slice());
    fs.add_dir("/dst");
    fs.deny_read("/src/secret");
    let elevated = fs.bypass_permissions_clone();

    let op = start_copy_interactive(
        fs.clone(),
        fs.clone(),
        vec![PathBuf::from("/src")],
        PathBuf::from("/dst"),
    );

    let prompt = wait_for_permission_prompt(&op);
    assert_eq!(prompt.action, FsAction::ReadDir);
    assert_eq!(prompt.path, PathBuf::from("/src/secret"));
    assert!(op.resolve_permission_for(prompt.id, PermissionResolution::ElevateSingle(elevated)));

    let prog = op.wait();
    assert_eq!(prog.state, FileOpState::Completed);
    assert_eq!(prog.files_done, 2);
    assert_eq!(
        fs.read_file_bytes(Path::new("/dst/src/readable.txt"))
            .as_deref(),
        Some(b"hello".as_slice())
    );
    assert_eq!(
        fs.read_file_bytes(Path::new("/dst/src/secret/hidden.txt"))
            .as_deref(),
        Some(b"secret".as_slice())
    );
}

#[test]
fn copy_folder_with_unreadable_child_dir_skip_copies_readable_files() {
    let fs = Arc::new(MockFs::new(true));
    fs.add_file("/src/readable.txt", b"hello".as_slice());
    fs.add_file("/src/secret/hidden.txt", b"secret".as_slice());
    fs.add_dir("/dst");
    fs.deny_read("/src/secret");

    let op = start_copy_interactive(
        fs.clone(),
        fs.clone(),
        vec![PathBuf::from("/src")],
        PathBuf::from("/dst"),
    );

    let prompt = wait_for_permission_prompt(&op);
    assert_eq!(prompt.action, FsAction::ReadDir);
    assert_eq!(prompt.path, PathBuf::from("/src/secret"));
    assert!(op.resolve_permission_for(prompt.id, PermissionResolution::Skip));

    let prog = op.wait();
    assert_eq!(prog.state, FileOpState::Completed);
    assert_eq!(prog.files_done, 1);
    assert_eq!(
        fs.read_file_bytes(Path::new("/dst/src/readable.txt"))
            .as_deref(),
        Some(b"hello".as_slice())
    );
    assert!(!fs.exists(Path::new("/dst/src/secret/hidden.txt")));
}
