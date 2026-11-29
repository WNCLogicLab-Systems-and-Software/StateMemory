#![cfg(unix)]

use statememory::generated_cleanup::safe_purge_generated_directory;
use statememory::generated_manifest::{
    compute_sha256, publish_manifest_file, ConflictKind, GeneratedManifest, GeneratedSession,
    StagedTempEntry, StagedTempPhase, TEMP_FILE_PREFIX,
};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use tempfile::{tempdir, TempDir};

const TARGET: &str = "Notes/new.md";
const CONTENT: &[u8] = b"# Expected generated note\n";

// Reproduce the on-disk journal phases using only disposable synthetic files.
fn journal(phase: StagedTempPhase) -> (TempDir, PathBuf, PathBuf) {
    let fixture = tempdir().unwrap();
    let root = fixture.path().join("Generated");
    fs::create_dir_all(root.join("Notes")).unwrap();
    let nonce = "r04-1";
    let temp_rel = format!("Notes/{TEMP_FILE_PREFIX}new.md-{nonce}");
    let temp = root.join(&temp_rel);
    let parent = fs::metadata(root.join("Notes")).unwrap();
    let mut manifest = GeneratedManifest::new();
    manifest.record_file(
        Path::new(TARGET),
        CONTENT,
        "note:new",
        "core",
        "2026-11-27T00:00:00Z",
    );
    let entry = manifest.files.get_mut(TARGET).unwrap();
    entry.pending_sha256 = Some(compute_sha256(CONTENT));
    entry.uncommitted_create = true;
    let mut staged = StagedTempEntry {
        target_key: TARGET.to_owned(),
        expected_sha256: compute_sha256(CONTENT),
        staging_nonce: Some(nonce.to_owned()),
        expected_size: Some(CONTENT.len() as u64),
        observed_size: None,
        dev: None,
        ino: None,
        parent_dev: Some(parent.dev()),
        parent_ino: Some(parent.ino()),
        created_ctime_sec: None,
        created_ctime_nsec: None,
        observed_partial_sha256: None,
        phase,
    };
    if phase != StagedTempPhase::Proposed {
        fs::write(&temp, CONTENT).unwrap();
        let meta = fs::metadata(&temp).unwrap();
        staged.dev = Some(meta.dev());
        staged.ino = Some(meta.ino());
        staged.observed_size = Some(meta.len());
        staged.created_ctime_sec = Some(meta.ctime());
        staged.created_ctime_nsec = Some(meta.ctime_nsec());
    }
    manifest.staged_temps.insert(temp_rel, staged);
    manifest.save(&root).unwrap();
    (fixture, root, temp)
}

fn assert_ambiguous_preserved(root: &Path) {
    let session = GeneratedSession::open(root).unwrap();
    assert!(
        !session.manifest().files.contains_key(TARGET),
        "an interrupted proposal must not grant ownership of an identical external file"
    );
    let conflicts = session.commit().unwrap();
    assert!(
        conflicts.iter().any(|conflict| {
            conflict.relative_path == TARGET
                && conflict.kind == ConflictKind::UnmanifestedExistingFile
                && conflict
                    .reason
                    .as_deref()
                    .is_some_and(|reason| reason.contains("ownership"))
        }),
        "ambiguous final destination must report an ownership conflict: {conflicts:?}"
    );
    // Recovery is durably conservative even if interrupted before a subsequent generation.
    drop(GeneratedSession::open(root).unwrap());
    let purged = safe_purge_generated_directory(root).unwrap();
    assert!(!purged.iter().any(|path| path == &root.join(TARGET)));
    assert_eq!(fs::read(root.join(TARGET)).unwrap(), CONTENT);
}

#[test]
fn proposal_journal_without_destination_is_abandoned() {
    let (_fixture, root, _temp) = journal(StagedTempPhase::Proposed);
    let session = GeneratedSession::open(&root).unwrap();
    assert!(!session.manifest().files.contains_key(TARGET));
    assert!(session.manifest().staged_temps.is_empty());
    assert!(session.commit().unwrap().is_empty());
    assert!(!root.join(TARGET).exists());
}

#[test]
fn proposal_journal_cannot_adopt_identical_external_destination() {
    let (_fixture, root, _temp) = journal(StagedTempPhase::Proposed);
    fs::write(root.join(TARGET), CONTENT).unwrap();
    assert_ambiguous_preserved(&root);
}

#[test]
fn missing_synced_temp_cannot_adopt_identical_foreign_inode() {
    let (_fixture, root, temp) = journal(StagedTempPhase::Synced);
    let original = fs::File::open(&temp).unwrap();
    fs::remove_file(&temp).unwrap();
    fs::write(root.join(TARGET), CONTENT).unwrap();
    assert_ne!(
        original.metadata().unwrap().ino(),
        fs::metadata(root.join(TARGET)).unwrap().ino()
    );
    assert_ambiguous_preserved(&root);
}

#[test]
fn absent_staging_record_cannot_adopt_identical_destination() {
    let (_fixture, root, _temp) = journal(StagedTempPhase::Proposed);
    let mut manifest = GeneratedManifest::load(&root).unwrap();
    manifest.staged_temps.clear();
    manifest.save(&root).unwrap();
    fs::write(root.join(TARGET), CONTENT).unwrap();
    assert_ambiguous_preserved(&root);
}

#[test]
fn created_phase_is_insufficient_even_when_final_inode_matches() {
    let (_fixture, root, temp) = journal(StagedTempPhase::Created);
    fs::rename(temp, root.join(TARGET)).unwrap();
    assert_ambiguous_preserved(&root);
}

#[test]
fn durable_committed_publication_recovers_ownership_and_is_purgeable() {
    let fixture = tempdir().unwrap();
    let root = fixture.path().join("Generated");
    publish_manifest_file(
        &root,
        Path::new(TARGET),
        CONTENT,
        "note:new",
        "core",
        "2026-11-27T00:00:00Z",
    )
    .unwrap();
    let session = GeneratedSession::open(&root).unwrap();
    let entry = session.manifest().files.get(TARGET).unwrap();
    assert!(!entry.uncommitted_create);
    assert!(entry.pending_sha256.is_none());
    assert!(session
        .manifest()
        .is_file_owned_and_unmodified(&root, Path::new(TARGET)));
    assert!(session.commit().unwrap().is_empty());
    assert!(safe_purge_generated_directory(&root)
        .unwrap()
        .contains(&root.join(TARGET)));
    assert!(!root.join(TARGET).exists());
}

#[test]
fn unchanged_inode_modified_synced_temp_is_preserved_through_purge() {
    let (_fixture, root, temp) = journal(StagedTempPhase::Synced);
    let ino = fs::metadata(&temp).unwrap().ino();
    let modified = b"# External content stays here\n";
    fs::write(&temp, modified).unwrap();
    assert_eq!(fs::metadata(&temp).unwrap().ino(), ino);
    let session = GeneratedSession::open(&root).unwrap();
    assert!(session
        .commit()
        .unwrap()
        .iter()
        .any(|conflict| conflict.kind == ConflictKind::AmbiguousStagedTempFile));
    safe_purge_generated_directory(&root).unwrap();
    assert_eq!(fs::read(&temp).unwrap(), modified);
}

#[test]
fn missing_ownership_factors_prevent_adoption_of_published_inode() {
    for factor in ["nonce", "expected_size", "observed_size", "parent", "hash"] {
        let (_fixture, root, temp) = journal(StagedTempPhase::Synced);
        fs::rename(temp, root.join(TARGET)).unwrap();
        let mut manifest = GeneratedManifest::load(&root).unwrap();
        let staged = manifest.staged_temps.values_mut().next().unwrap();
        match factor {
            "nonce" => staged.staging_nonce = None,
            "expected_size" => staged.expected_size = None,
            "observed_size" => staged.observed_size = None,
            "parent" => staged.parent_ino = None,
            "hash" => staged.expected_sha256 = compute_sha256(b"different proposal"),
            _ => unreachable!(),
        }
        manifest.save(&root).unwrap();
        assert_ambiguous_preserved(&root);
    }
}

#[test]
fn still_present_synced_temp_does_not_establish_final_publication() {
    let (_fixture, root, temp) = journal(StagedTempPhase::Synced);
    fs::hard_link(&temp, root.join(TARGET)).unwrap();
    assert_ambiguous_preserved(&root);
    assert!(
        !temp.exists(),
        "verified unrenamed temporary file is still safely cleaned"
    );
}

#[test]
fn uncommitted_rename_without_durable_publication_is_preserved() {
    let (_fixture, root, temp) = journal(StagedTempPhase::Synced);
    fs::rename(temp, root.join(TARGET)).unwrap();
    assert_ambiguous_preserved(&root);
}

#[test]
fn stale_recycled_inode_evidence_cannot_adopt_identical_external_destination() {
    let (_fixture, root, temp) = journal(StagedTempPhase::Synced);
    fs::remove_file(temp).unwrap();
    fs::write(root.join(TARGET), CONTENT).unwrap();
    let external = fs::metadata(root.join(TARGET)).unwrap();
    let mut manifest = GeneratedManifest::load(&root).unwrap();
    let staged = manifest.staged_temps.values_mut().next().unwrap();
    // Deterministically model a stale identity whose device/inode has been reused.
    // This does not claim the fixture filesystem actually recycled the old inode.
    staged.dev = Some(external.dev());
    staged.ino = Some(external.ino());
    manifest.save(&root).unwrap();
    assert_ambiguous_preserved(&root);
}
