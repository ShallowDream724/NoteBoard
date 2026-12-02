use noteboard_document::{Format, image_assets};
use noteboard_workspace::image_assets::{is_recovery_image, publish, store_bytes};
use std::{
    collections::HashMap,
    fs, io,
    path::{Component, Path, PathBuf},
};

pub(crate) type References = HashMap<String, String>;

pub(crate) struct Prepared {
    pub content: String,
    pub references: References,
}

pub(crate) fn prepare(
    format: Format,
    source: &str,
    destination: &Path,
    folder: &str,
) -> io::Result<Option<Prepared>> {
    let mut prepared = None;
    let mut references = References::new();
    let content = image_assets::rewrite(format, source, |image| -> io::Result<Option<String>> {
        if let Some(stored) = references.get(image) {
            return Ok(Some(stored.clone()));
        }
        let path = Path::new(image);
        let data = image_assets::inline_image_data(image)
            .transpose()
            .map_err(io::Error::other)?;
        if data.is_none()
            && (!is_recovery_image(path) || !allowed_recovery_source(path, destination))
        {
            return Ok(None);
        }
        if prepared.is_none() {
            prepared = Some(directory(destination, folder)?);
        }
        let (target, relative) = prepared.as_ref().unwrap();
        let filename = match data {
            Some((extension, bytes)) => store_bytes(target, extension, &bytes),
            None => publish(path, target),
        }
        .map_err(io::Error::other)?;
        let result = format!("{relative}/{filename}");
        references.insert(image.into(), result.clone());
        Ok(Some(result))
    })?;
    Ok(content.map(|content| Prepared {
        content,
        references,
    }))
}

fn allowed_recovery_source(path: &Path, destination: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::path::Prefix;
        let Some(Component::Prefix(source)) = path.components().next() else {
            return false;
        };
        return match source.kind() {
            Prefix::Disk(_) | Prefix::VerbatimDisk(_) => true,
            Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => {
                let Some(Component::Prefix(target)) = destination.components().next() else {
                    return false;
                };
                match target.kind() {
                    Prefix::UNC(other_server, other_share)
                    | Prefix::VerbatimUNC(other_server, other_share) => {
                        server.eq_ignore_ascii_case(other_server)
                            && share.eq_ignore_ascii_case(other_share)
                    }
                    _ => false,
                }
            }
            _ => false,
        };
    }
    #[cfg(not(windows))]
    {
        let _ = (path, destination);
        true
    }
}

fn directory(destination: &Path, folder: &str) -> io::Result<(PathBuf, String)> {
    let root = destination
        .parent()
        .filter(|parent| parent.is_absolute())
        .ok_or_else(|| io::Error::other("图片保存需要文档路径"))?;
    let folder = folder.trim();
    let folder = if folder.is_empty() {
        "img".into()
    } else {
        folder.replace('\\', "/")
    };
    let invalid = || io::Error::other("图片目录必须位于文档目录内");
    let mut canonical = fs::canonicalize(root)?;
    let mut relative = PathBuf::new();
    for component in Path::new(&folder).components() {
        match component {
            Component::CurDir => continue,
            Component::Normal(component) => {
                let component_text = component.to_str().ok_or_else(invalid)?;
                if component_text.chars().any(|ch| {
                    ch.is_control() || matches!(ch, ':' | '<' | '>' | '|' | '?' | '*' | '"')
                }) {
                    return Err(invalid());
                }
                relative.push(component);
            }
            _ => return Err(invalid()),
        }
    }
    if relative.as_os_str().is_empty() {
        return Err(invalid());
    }
    let target = root.join(&relative);
    for component in relative.components() {
        let next = canonical.join(component);
        if let Err(error) = fs::create_dir(&next)
            && error.kind() != io::ErrorKind::AlreadyExists
        {
            return Err(error);
        }
        let checked = fs::canonicalize(&next)?;
        if !checked.is_dir() || !checked.starts_with(&canonical) || checked == canonical {
            return Err(invalid());
        }
        canonical = checked;
    }
    let relative = relative
        .to_str()
        .ok_or_else(invalid)?
        .replace('\\', "/")
        .replace('%', "%25")
        .replace('#', "%23");
    Ok((target, format!("./{relative}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_image_directory_and_repeated_data_use_one_file_and_forbid_parent_paths() {
        let directory = tempfile::tempdir().unwrap();
        let note = directory.path().join("笔记.md");
        let text = "![甲](data:image/png;base64,YWJj)\n\n![乙](data:image/png;base64,YWJj)\n";
        let result = prepare(Format::Markdown, text, &note, "附件/草稿 图像")
            .unwrap()
            .unwrap();
        assert_eq!(result.references.len(), 1);
        let relative = result.references.values().next().unwrap();
        assert!(relative.starts_with("./附件/草稿 图像/"));
        assert!(result.content.contains(&format!("![乙](<{relative}>)")));
        assert_eq!(
            fs::read(directory.path().join(&relative[2..])).unwrap(),
            b"abc"
        );
        assert!(prepare(Format::Markdown, text, &note, "../outside").is_err());
    }
}
