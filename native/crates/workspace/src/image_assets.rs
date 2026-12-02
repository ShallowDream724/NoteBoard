use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
};

pub const RECOVERY_DIRECTORY: &str = ".noteboard-assets";
pub const MAX_EMBEDDED_IMAGE_BYTES: usize = 24 * 1024 * 1024;

pub fn stage_bytes(root: &Path, extension: &str, bytes: &[u8]) -> Result<String, String> {
    let directory = root.join(RECOVERY_DIRECTORY);
    let filename = store_bytes(&directory, extension, bytes)?;
    directory
        .join(filename)
        .to_str()
        .map(|path| path.replace('\\', "/"))
        .ok_or_else(|| "恢复图片路径无效".into())
}

pub fn is_recovery_image(path: &Path) -> bool {
    path.is_absolute()
        && path
            .parent()
            .and_then(Path::file_name)
            .and_then(|name| name.to_str())
            == Some(RECOVERY_DIRECTORY)
        && path
            .file_stem()
            .and_then(|name| name.to_str())
            .is_some_and(|stem| {
                stem.len() == 64 && stem.bytes().all(|byte| byte.is_ascii_hexdigit())
            })
        && path
            .extension()
            .and_then(|name| name.to_str())
            .is_some_and(image_extension)
}

fn image_extension(extension: &str) -> bool {
    matches!(
        extension,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "avif" | "ico"
    )
}
fn commit_image(
    temporary: tempfile::NamedTempFile,
    target: &Path,
    expected: &str,
) -> Result<(), String> {
    temporary
        .as_file()
        .sync_all()
        .map_err(|error| error.to_string())?;
    if let Err(error) = temporary.persist_noclobber(target) {
        if !target.exists() || digest(target)? != expected {
            return Err(format!("无法保存图片：{}", error.error));
        }
    }
    Ok(())
}
pub fn store_bytes(directory: &Path, extension: &str, data: &[u8]) -> Result<String, String> {
    if !directory.is_absolute() {
        return Err("图片目录需要绝对路径".into());
    }
    if !image_extension(extension) {
        return Err("图片扩展名无效".into());
    }
    let hash = format!("{:x}", Sha256::digest(data));
    let filename = format!("{}.{}", hash, extension);
    let target = directory.join(&filename);
    if target.exists() {
        if digest(&target)? != hash {
            return Err("已有图片内容与资源标识不一致，未覆盖文件".into());
        }
        return Ok(filename);
    }
    std::fs::create_dir_all(directory).map_err(|error| error.to_string())?;
    let mut temporary =
        tempfile::NamedTempFile::new_in(directory).map_err(|error| error.to_string())?;
    temporary
        .write_all(data)
        .map_err(|error| error.to_string())?;
    commit_image(temporary, &target, &hash)?;
    Ok(filename)
}

fn digest(path: &Path) -> Result<String, String> {
    let mut file =
        File::open(path).map_err(|error| format!("无法读取图片 {}：{}", path.display(), error))?;
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let count = file.read(&mut buffer).map_err(|error| error.to_string())?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    Ok(format!("{:x}", hash.finalize()))
}

pub fn publish(source: &Path, directory: &Path) -> Result<String, String> {
    if !source.is_absolute() || !directory.is_absolute() {
        return Err("恢复图片与目标目录需要绝对路径".into());
    }
    let filename = source
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("恢复图片路径无效")?;
    let stem = source
        .file_stem()
        .and_then(|name| name.to_str())
        .ok_or("恢复图片路径无效")?;
    if !is_recovery_image(source) {
        return Err("仅可发布 NoteBoard 恢复图片".into());
    }
    let target = directory.join(filename);
    if target.exists() {
        if digest(source)? != stem || digest(&target)? != stem {
            return Err("图片内容与资源标识不一致，已保留现有文件".into());
        }
        return Ok(filename.into());
    }
    std::fs::create_dir_all(directory).map_err(|error| format!("无法创建图片目录：{}", error))?;
    let mut input = File::open(source)
        .map_err(|error| format!("无法读取恢复图片 {}：{}", source.display(), error))?;
    let mut temporary =
        tempfile::NamedTempFile::new_in(directory).map_err(|error| error.to_string())?;
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let count = input.read(&mut buffer).map_err(|error| error.to_string())?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
        temporary
            .write_all(&buffer[..count])
            .map_err(|error| error.to_string())?;
    }
    if format!("{:x}", hash.finalize()) != stem {
        return Err("恢复图片内容已改变，未发布图片".into());
    }
    // A concurrent save may publish identical content, but cannot replace an
    // unrelated destination or remove the durable recovery source.
    commit_image(temporary, &target, stem)?;
    Ok(filename.into())
}
