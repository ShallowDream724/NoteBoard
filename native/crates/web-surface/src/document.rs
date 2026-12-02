use std::{
    ffi::OsString,
    fs::File,
    io::{Read, Seek},
    os::windows::{ffi::OsStringExt, fs::MetadataExt, io::AsRawHandle},
    path::{Component, Path, PathBuf, Prefix},
};

use percent_encoding::percent_decode_str;
use quick_xml::{Reader, events::Event};
use url::Url;
use uuid::Uuid;
use windows::{
    Win32::{
        Foundation::HANDLE,
        Storage::FileSystem::{
            FILE_ATTRIBUTE_REPARSE_POINT, FILE_NAME_NORMALIZED, GetDriveTypeW,
            GetFinalPathNameByHandleW,
        },
        System::WindowsProgramming::{DRIVE_CDROM, DRIVE_FIXED, DRIVE_RAMDISK, DRIVE_REMOVABLE},
    },
    core::PCWSTR,
};

const ASSET_PREFIX: &str = "local";
const MIME_SNIFF_BYTES: usize = 8192;
const MAX_ASSET_BYTES: u64 = 64 * 1024 * 1024;
const EXPORT_RUNTIME_PATH: &str = "/__noteboard/export-enhancement.js";
const EXPORT_RUNTIME: &str =
    include_str!("../../../../src/features/export/standaloneEnhancement.runtime.js");

// Inspect the browser's parsed static DOM without evaluating any authored code.
// The conditions match the stable preview's htmlPreviewAssets.ts.
pub(crate) const SCRIPT_NOTICE_PROBE: &str = r#"(() => {
    const html = 'http://www.w3.org/1999/xhtml';
    const svg = 'http://www.w3.org/2000/svg';
    const javascriptTypes = new Set([
        'application/ecmascript', 'application/javascript', 'application/x-ecmascript',
        'application/x-javascript', 'text/ecmascript', 'text/javascript',
        'text/javascript1.0', 'text/javascript1.1', 'text/javascript1.2',
        'text/javascript1.3', 'text/javascript1.4', 'text/javascript1.5',
        'text/jscript', 'text/livescript', 'text/x-ecmascript', 'text/x-javascript',
    ]);
    const scripts = Array.from(document.querySelectorAll('script'));
    const hasScript = scripts.some(script => {
        if (script.namespaceURI === svg) return true;
        const language = script.getAttribute('language')?.toLowerCase();
        const type = script.getAttribute('type')?.toLowerCase() ?? (language ? 'text/' + language : '');
        return type === '' || type === 'module' || javascriptTypes.has(type.trim());
    });
    if (!hasScript) return null;
    for (const canvas of document.querySelectorAll('canvas:not([hidden])')) {
        if (canvas.namespaceURI === html) return 'canvas';
    }
    const body = document.body;
    if (!body || body.hasAttribute('hidden')) return 'empty-body';
    const nonContent = new Set(['script', 'style', 'template', 'noscript']);
    const media = new Set(['img', 'audio', 'video', 'source', 'iframe', 'embed', 'object']);
    const sourceAttributes = ['src', 'srcset', 'poster', 'srcdoc', 'data'];
    // A DOM traversal callback (such as a TreeWalker filter) cannot run
    // inside a page with scripting disabled. Walk the DOM directly.
    let node = body;
    for (;;) {
        let skipChildren = false;
        if (node.nodeType === Node.TEXT_NODE && /\S/.test(node.nodeValue)) return null;
        if (node.nodeType === Node.ELEMENT_NODE) {
            const tag = node.localName;
            skipChildren = nonContent.has(tag) || node.hasAttribute('hidden');
            if (!skipChildren) {
                if (media.has(tag) && sourceAttributes.some(name => node.getAttribute(name)?.trim())) return null;
                if (tag === 'svg' && Array.from(node.children).some(child => child.localName !== 'defs')) return null;
            }
        }
        if (!skipChildren && node.firstChild) {
            node = node.firstChild;
            continue;
        }
        while (node !== body && !node.nextSibling) node = node.parentNode;
        if (node === body) return 'empty-body';
        node = node.nextSibling;
    }
})()"#;

#[derive(Clone, Copy)]
pub(crate) enum ResourceKind {
    Image,
    Font,
}

pub(crate) struct PreviewDocument {
    url: Url,
    asset_root: Option<PathBuf>,
    source: String,
    csp: String,
    runtime_url: Option<String>,
}

impl PreviewDocument {
    pub(crate) fn new(
        saved_path: Option<&Path>,
        project_root: Option<&Path>,
        source: &str,
    ) -> Self {
        let host = format!("preview-{}.noteboard.invalid", Uuid::new_v4().simple());
        let mut url = Url::parse(&format!("https://{host}/")).expect("valid preview origin");
        let file_name = saved_path
            .and_then(Path::file_name)
            .and_then(|name| name.to_str())
            .unwrap_or("document.html");
        let asset_base = saved_path
            .and_then(Path::parent)
            .and_then(local_directory)
            .map(|directory| authorized_base(directory, project_root));
        {
            let mut segments = url
                .path_segments_mut()
                .expect("preview URL supports path segments");
            segments.push(ASSET_PREFIX);
            if let Some((_, directory_segments)) = &asset_base {
                segments.extend(directory_segments);
            }
            segments.push(file_name);
        }
        let origin = url.origin().ascii_serialization();
        let generated = generated_head_end(source);
        let runtime_url = generated.map(|_| format!("{origin}{EXPORT_RUNTIME_PATH}"));
        let script_policy = runtime_url.as_ref().map_or_else(
            || "sandbox;".to_owned(),
            |runtime| {
                format!("sandbox allow-scripts; script-src {runtime}; script-src-attr 'none';")
            },
        );
        let csp = format!(
            "{script_policy} default-src 'none'; img-src {origin} data:; font-src {origin} data:; \
             style-src 'unsafe-inline'; base-uri {origin}; form-action 'none'; frame-ancestors 'none'"
        );
        let source = match (generated, runtime_url.as_deref()) {
            (Some(head_end), Some(runtime_url)) => {
                let (head, remaining) = source.split_at(head_end);
                format!(
                    "{head}<style>.export-page-actions{{display:none!important}}</style>\
                        <script src=\"{runtime_url}\" defer></script>{remaining}"
                )
            }
            _ => source.to_owned(),
        };
        Self {
            url,
            asset_root: asset_base.map(|(root, _)| root),
            source,
            csp,
            runtime_url,
        }
    }

    pub(crate) fn url(&self) -> &str {
        self.url.as_str()
    }

    pub(crate) fn html(&self) -> &[u8] {
        self.source.as_bytes()
    }

    pub(crate) fn csp(&self) -> &str {
        &self.csp
    }

    pub(crate) fn has_enhancement(&self) -> bool {
        self.runtime_url.is_some()
    }

    pub(crate) fn enhancement_at(&self, uri: &str) -> Option<&'static [u8]> {
        (self.runtime_url.as_deref() == Some(uri)).then_some(EXPORT_RUNTIME.as_bytes())
    }

    pub(crate) fn permits_navigation(&self, uri: &str) -> bool {
        // Same-document anchors remain usable. A query or a different path
        // must never send an HTML preview through the local resource route.
        uri.split_once('#').map_or(uri, |(path, _)| path) == self.url()
    }

    pub(crate) fn read_asset(
        &self,
        uri: &str,
        kind: ResourceKind,
    ) -> Option<(&'static str, Vec<u8>)> {
        let directory = self.asset_root.as_ref()?;
        let candidate = asset_path(&self.url, uri, directory)?;
        let mime = declared_mime(&candidate, kind)?;

        // Avoid following junctions or symbolic links when looking up
        // authored URLs. Check the actual open handle too in case the file
        // or a directory changed between lookup and open.
        if !direct_asset_path(directory, &candidate) {
            return None;
        }
        let resolved = candidate.canonicalize().ok()?;
        if !resolved.starts_with(directory) || !is_local_drive(&resolved) {
            return None;
        }
        let mut file = File::open(resolved).ok()?;
        if !final_file_path(&file)?.starts_with(directory) {
            return None;
        }
        let metadata = file.metadata().ok()?;
        if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_ASSET_BYTES {
            return None;
        }

        let mut header = Vec::with_capacity(MIME_SNIFF_BYTES);
        (&mut file)
            .take(MIME_SNIFF_BYTES as u64)
            .read_to_end(&mut header)
            .ok()?;
        if !matches_mime(&header, mime) {
            return None;
        }
        file.rewind().ok()?;
        let mut content = Vec::with_capacity(metadata.len() as usize);
        file.take(MAX_ASSET_BYTES + 1)
            .read_to_end(&mut content)
            .ok()?;
        (content.len() as u64 <= MAX_ASSET_BYTES).then_some((mime, content))
    }
}

fn authorized_base(directory: PathBuf, project_root: Option<&Path>) -> (PathBuf, Vec<String>) {
    if let Some(root) = project_root.and_then(local_directory) {
        if let Ok(relative) = directory.strip_prefix(&root) {
            let segments = relative
                .iter()
                .map(|segment| {
                    segment
                        .to_str()
                        .filter(|segment| valid_segment(segment))
                        .map(str::to_owned)
                })
                .collect::<Option<Vec<_>>>();
            if let Some(segments) = segments {
                return (root, segments);
            }
        }
    }
    (directory, Vec::new())
}

/// Match the generated prefix used by the stable browser preview. The
/// marker enables the shipped runtime URL through CSP, never authored JS.
fn generated_head_end(source: &str) -> Option<usize> {
    const DOCTYPE: &str = "<!doctype html>";
    const GENERATED_HEAD: &str = r#"<html lang="zh-CN" data-noteboard-export><head>"#;
    if !source.get(..DOCTYPE.len())?.eq_ignore_ascii_case(DOCTYPE) {
        return None;
    }
    let html = source[DOCTYPE.len()..].trim_start();
    html.get(..GENERATED_HEAD.len())?
        .eq_ignore_ascii_case(GENERATED_HEAD)
        .then_some(source.len() - html.len() + GENERATED_HEAD.len())
}

fn direct_asset_path(directory: &Path, candidate: &Path) -> bool {
    let Ok(relative) = candidate.strip_prefix(directory) else {
        return false;
    };
    let mut path = directory.to_path_buf();
    for segment in relative {
        path.push(segment);
        let Ok(metadata) = std::fs::symlink_metadata(&path) else {
            return false;
        };
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
            return false;
        }
    }
    true
}

fn asset_path(origin: &Url, uri: &str, directory: &Path) -> Option<PathBuf> {
    let url = Url::parse(uri).ok()?;
    if url.origin() != origin.origin() || !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    let mut segments = url.path_segments()?;
    if segments.next()? != ASSET_PREFIX {
        return None;
    }
    let mut candidate = directory.to_path_buf();
    for segment in segments {
        let name = percent_decode_str(segment).decode_utf8().ok()?;
        if !valid_segment(&name) {
            return None;
        }
        candidate.push(name.as_ref());
    }
    Some(candidate)
}

fn valid_segment(name: &str) -> bool {
    if name.is_empty()
        || name.ends_with(['.', ' '])
        || name
            .chars()
            .any(|c| c.is_ascii_control() || "/\\:<>\"|?*".contains(c))
    {
        return false;
    }
    // DOS device names also resolve with an extension on ordinary NT paths.
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return false;
    }
    let device_number = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"));
    !matches!(
        device_number,
        Some("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
    )
}

fn local_directory(directory: &Path) -> Option<PathBuf> {
    if !is_local_drive(directory) {
        return None;
    }
    let canonical = directory.canonicalize().ok()?;
    (is_local_drive(&canonical) && canonical.is_dir()).then_some(canonical)
}

fn is_local_drive(path: &Path) -> bool {
    let mut parts = path.components();
    let Some(Component::Prefix(prefix)) = parts.next() else {
        return false;
    };
    let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else {
        return false;
    };
    if !matches!(parts.next(), Some(Component::RootDir)) {
        return false;
    }
    let drive = [u16::from(letter), b':' as u16, b'\\' as u16, 0];
    let kind = unsafe { GetDriveTypeW(PCWSTR(drive.as_ptr())) };
    matches!(
        kind,
        DRIVE_REMOVABLE | DRIVE_FIXED | DRIVE_CDROM | DRIVE_RAMDISK
    )
}

fn final_file_path(file: &File) -> Option<PathBuf> {
    let handle = HANDLE(file.as_raw_handle().cast());
    let mut buffer = vec![0; 260];
    let mut length =
        unsafe { GetFinalPathNameByHandleW(handle, &mut buffer, FILE_NAME_NORMALIZED) } as usize;
    if length >= buffer.len() {
        buffer.resize(length + 1, 0);
        length = unsafe { GetFinalPathNameByHandleW(handle, &mut buffer, FILE_NAME_NORMALIZED) }
            as usize;
    }
    (length > 0 && length < buffer.len())
        .then(|| PathBuf::from(OsString::from_wide(&buffer[..length])))
}

fn declared_mime(path: &Path, kind: ResourceKind) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    match (kind, extension.as_str()) {
        (ResourceKind::Image, "png") => Some("image/png"),
        (ResourceKind::Image, "jpeg" | "jpg") => Some("image/jpeg"),
        (ResourceKind::Image, "gif") => Some("image/gif"),
        (ResourceKind::Image, "webp") => Some("image/webp"),
        (ResourceKind::Image, "svg") => Some("image/svg+xml"),
        (ResourceKind::Image, "bmp") => Some("image/bmp"),
        (ResourceKind::Image, "avif") => Some("image/avif"),
        (ResourceKind::Image, "ico") => Some("image/vnd.microsoft.icon"),
        (ResourceKind::Font, "woff") => Some("font/woff"),
        (ResourceKind::Font, "woff2") => Some("font/woff2"),
        (ResourceKind::Font, "ttf") => Some("font/ttf"),
        (ResourceKind::Font, "otf") => Some("font/otf"),
        _ => None,
    }
}

fn matches_mime(header: &[u8], expected: &str) -> bool {
    if expected == "image/svg+xml" {
        let mut xml = Reader::from_reader(header);
        xml.config_mut().trim_text(true);
        loop {
            match xml.read_event() {
                Ok(Event::Start(root) | Event::Empty(root)) => {
                    return root.local_name().as_ref() == b"svg";
                }
                Ok(Event::Decl(_) | Event::Comment(_) | Event::DocType(_) | Event::PI(_)) => {}
                Ok(Event::Text(text)) if text.is_empty() => {}
                _ => return false,
            }
        }
    }

    let actual = infer::get(header).map(|file_type| file_type.mime_type());
    actual == Some(expected)
        || matches!(
            (expected, actual),
            ("image/vnd.microsoft.icon", Some("image/x-icon"))
                | ("font/woff" | "font/woff2", Some("application/font-woff"))
                | ("font/ttf" | "font/otf", Some("application/font-sfnt"))
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn only_serves_requested_images_and_fonts_from_the_document_directory() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("notes");
        let images = root.join("figures");
        fs::create_dir_all(&images).unwrap();
        let svg = b"<svg xmlns='http://www.w3.org/2000/svg' width='20' height='20'/>";
        fs::write(images.join("图 #1.svg"), svg).unwrap();
        fs::write(root.join("renamed.svg"), b"<html>private data</html>").unwrap();
        fs::write(temp.path().join("private.svg"), svg).unwrap();
        let saved = root.join("document.html");
        fs::write(&saved, "saved").unwrap();
        let preview = PreviewDocument::new(Some(&saved), None, "unsaved");
        assert_eq!(preview.html(), b"unsaved");
        let image = preview
            .url
            .join("figures/%E5%9B%BE%20%231.svg?size=2")
            .unwrap();
        assert_eq!(
            preview.read_asset(image.as_str(), ResourceKind::Image),
            Some(("image/svg+xml", svg.to_vec()))
        );
        assert!(
            preview
                .read_asset(image.as_str(), ResourceKind::Font)
                .is_none()
        );
        let renamed = preview.url.join("renamed.svg").unwrap();
        assert!(
            preview
                .read_asset(renamed.as_str(), ResourceKind::Image)
                .is_none()
        );
        assert!(
            preview
                .read_asset("file:///C:/private.svg", ResourceKind::Image)
                .is_none()
        );
        for reference in [
            "../private.svg",
            "figures%2F图%20%231.svg",
            "figures%5C图%20%231.svg",
            "renamed.svg%3Asecret",
            "NUL.png",
            "https://another.noteboard.invalid/local/figures/%E5%9B%BE%20%231.svg",
        ] {
            let url = preview.url.join(reference).unwrap();
            assert!(
                preview
                    .read_asset(url.as_str(), ResourceKind::Image)
                    .is_none(),
                "{reference}"
            );
        }
        assert!(preview.permits_navigation(preview.url()));
        assert!(!preview.permits_navigation(image.as_str()));
    }

    #[test]
    fn blocks_an_existing_file_referenced_through_a_directory_junction() {
        use std::os::windows::process::CommandExt;
        use std::process::Command;

        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("notes");
        let outside = temp.path().join("outside");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("private.svg"), b"<svg/>").unwrap();
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let junction = root.join("linked");
        let result = Command::new("cmd.exe")
            .args(["/d", "/c", "mklink", "/j"])
            .arg(&junction)
            .arg(&outside)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );

        let preview = PreviewDocument::new(Some(&root.join("document.html")), None, "");
        let url = preview.url.join("linked/private.svg").unwrap();
        assert!(
            preview
                .read_asset(url.as_str(), ResourceKind::Image)
                .is_none()
        );
        fs::remove_dir(junction).unwrap();
    }
}
