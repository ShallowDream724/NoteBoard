#[cfg(all(test, windows))]
pub(crate) use noteboard_workspace::fsops::guarded_rename::{identity, rename};
pub use noteboard_workspace::fsops::guarded_rename::{persist_document, rename_document};

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveGuard {
    pub expected_identity: Option<String>,
}

#[cfg(all(test, windows))]
mod tests {
    use super::{identity, rename, rename_document};
    use crate::dto::{Encoding, Eol};
    use crate::fsio::write::write_with_encoding;
    use std::{fs, os::windows::fs::MetadataExt};

    #[test]
    fn guarded_case_only_rename_can_be_undone_and_redone() {
        let scratch = tempfile::tempdir().unwrap();
        let lower = scratch.path().join("note.md");
        let upper = scratch.path().join("NOTE.md");
        fs::write(&lower, "body").unwrap();
        let identity = rename(&lower, &upper, None).unwrap().unwrap();
        let current_name = || {
            fs::read_dir(scratch.path())
                .unwrap()
                .next()
                .unwrap()
                .unwrap()
                .file_name()
        };
        assert_eq!(current_name(), "NOTE.md");
        rename(&upper, &lower, Some(&identity)).unwrap();
        assert_eq!(current_name(), "note.md");
        rename(&lower, &upper, Some(&identity)).unwrap();
        assert_eq!(current_name(), "NOTE.md");
    }

    #[test]
    fn guarded_move_undo_keeps_same_file_edits_and_refuses_to_overwrite() {
        let scratch = tempfile::tempdir().unwrap();
        let source = scratch.path().join("notes.md");
        let folder = scratch.path().join("folder");
        fs::create_dir(&folder).unwrap();
        let destination = folder.join("notes.md");
        fs::write(&source, "before").unwrap();
        let identity = rename(&source, &destination, None).unwrap().unwrap();
        assert!(!source.exists());
        fs::write(&destination, "edited after moving").unwrap();
        fs::write(&source, "new file at the old location").unwrap();

        assert!(rename(&destination, &source, Some(&identity)).is_err());
        assert_eq!(
            fs::read_to_string(&source).unwrap(),
            "new file at the old location"
        );
        assert_eq!(
            fs::read_to_string(&destination).unwrap(),
            "edited after moving"
        );

        fs::remove_file(&source).unwrap();
        assert_eq!(
            rename(&destination, &source, Some(&identity)).unwrap(),
            Some(identity)
        );
        assert_eq!(fs::read_to_string(&source).unwrap(), "edited after moving");
    }

    #[test]
    fn guarded_move_checks_the_actual_entry_and_allows_directory_contents_to_change() {
        let scratch = tempfile::tempdir().unwrap();
        let source = scratch.path().join("notes");
        let folder = scratch.path().join("folder");
        let destination = folder.join("notes");
        fs::create_dir(&source).unwrap();
        fs::create_dir(&folder).unwrap();
        let identity = rename(&source, &destination, None).unwrap().unwrap();
        fs::write(destination.join("new.md"), "new child").unwrap();
        assert!(rename(&destination, &source, Some(&identity)).is_ok());
        assert_eq!(
            fs::read_to_string(source.join("new.md")).unwrap(),
            "new child"
        );

        let moved = rename(&source, &destination, None).unwrap().unwrap();
        fs::rename(&destination, folder.join("unrelated location")).unwrap();
        assert!(rename(&destination, &source, Some(&moved)).is_err());
        fs::create_dir(&destination).unwrap();
        fs::write(destination.join("replacement.md"), "unrelated").unwrap();
        assert!(rename(&destination, &source, Some(&moved)).is_err());
        assert!(!source.exists());
        assert_eq!(
            fs::read_to_string(destination.join("replacement.md")).unwrap(),
            "unrelated"
        );
    }

    #[test]
    fn document_move_survives_multiple_atomic_saves_and_replays_with_the_original_id() {
        let scratch = tempfile::tempdir().unwrap();
        let from = scratch.path().join("note.md");
        let to = scratch.path().join("renamed.md");
        fs::write(&from, "before").unwrap();
        let original = rename_document(&from, &to, None).unwrap().unwrap();
        for body in ["first save", "second save", "before"] {
            write_with_encoding(&to, body, Encoding::Utf8, Eol::Lf).unwrap();
        }
        assert_eq!(fs::metadata(&to).unwrap().file_attributes() & 0x100, 0);
        let saved = identity(&to).unwrap();
        assert_ne!(original, saved);
        // Imported copies still require their exact receipt identity.
        assert!(rename(&to, &from, Some(&original)).is_err());
        fs::write(&from, "another file").unwrap();
        assert!(rename_document(&to, &from, Some(&original)).is_err());
        assert_eq!(fs::read_to_string(&from).unwrap(), "another file");
        fs::remove_file(&from).unwrap();
        assert_eq!(
            rename_document(&to, &from, Some(&original)).unwrap(),
            Some(saved.clone())
        );
        assert_eq!(fs::read_to_string(&from).unwrap(), "before");
        assert_eq!(
            rename_document(&from, &to, Some(&original)).unwrap(),
            Some(saved)
        );
    }

    #[test]
    fn saving_an_external_replacement_does_not_attach_it_to_an_older_move() {
        let scratch = tempfile::tempdir().unwrap();
        let from = scratch.path().join("note.md");
        let to = scratch.path().join("renamed.md");
        fs::write(&from, "before").unwrap();
        let original = rename_document(&from, &to, None).unwrap().unwrap();
        let outside = scratch.path().join("other.md");
        fs::rename(&to, &outside).unwrap();
        fs::write(&to, "external replacement").unwrap();
        write_with_encoding(&to, "later save", Encoding::Utf8, Eol::Lf).unwrap();
        assert!(rename_document(&to, &from, Some(&original)).is_err());
        assert!(!from.exists());
        assert_eq!(fs::read_to_string(&outside).unwrap(), "before");
        assert_eq!(fs::read_to_string(&to).unwrap(), "later save");
    }
}
