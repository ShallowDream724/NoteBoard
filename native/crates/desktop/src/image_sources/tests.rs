use super::*;
use cpui::{ClipboardImage, VirtualFile};

fn bitmap() -> ClipboardImage {
    ClipboardImage::from_png(cpui_render::png::encode(1, 1, &[1, 2, 3, 255])).unwrap()
}

fn browser_offer() -> TransferData {
    TransferData {
        virtual_files: vec![VirtualFile {
            name: "original.bin".into(),
            bytes: b"<svg xmlns='http://www.w3.org/2000/svg'/>".to_vec(),
        }],
        image: Some(bitmap()),
        html: Some(HtmlFragment {
            fragment: "<a href='/article'><IMG src='../asset?id=3&amp;size=large'></a>".into(),
            source_url: Some("https://example.org/posts/42".into()),
        }),
        url: Some("https://example.org/preview.png".into()),
        text: Some("https://example.org/preview.png".into()),
        ..Default::default()
    }
}

#[test]
fn browser_representations_choose_one_original_then_fall_back_in_order() {
    let mut data = browser_offer();
    let file = &data.virtual_files[0];
    assert_eq!(
        image_items(&data),
        [ImageItem::Bytes {
            name: file.name.clone(),
            bytes: file.bytes.clone()
        }]
    );
    data.virtual_files[0].bytes = b"[InternetShortcut]\nURL=x".to_vec();
    assert!(
        matches!(&image_items(&data)[..], [ImageItem::Bytes { bytes, .. }] if bytes == bitmap().png())
    );
    data.virtual_files.clear();
    data.image = None;
    assert_eq!(
        image_items(&data),
        [ImageItem::Remote(
            Url::parse("https://example.org/asset?id=3&size=large").unwrap()
        )]
    );
    data.html = None;
    assert_eq!(
        image_items(&data),
        [ImageItem::Remote(
            Url::parse(data.url.as_ref().unwrap()).unwrap()
        )]
    );
    data.files = vec!["one.PNG".into(), "two.webp".into()];
    assert_eq!(
        image_items(&data),
        [
            ImageItem::File("one.PNG".into()),
            ImageItem::File("two.webp".into())
        ]
    );
    data.files.push("unrelated.txt".into());
    assert!(image_items(&data).is_empty());
    let mut shortcut = browser_offer();
    shortcut.files.push("page.url".into());
    assert!(matches!(
        &image_items(&shortcut)[..],
        [ImageItem::Bytes { .. }]
    ));
}

#[test]
fn clipboard_bitmap_and_embedded_or_local_html_images_need_no_download() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let image = bitmap();
    let mut data = TransferData {
        image: Some(image.clone()),
        ..Default::default()
    };
    assert!(
        matches!(&image_items(&data)[..], [ImageItem::Bytes { bytes, .. }] if bytes == image.png())
    );
    let path = std::env::temp_dir().join("图片 1.jpg");
    let url = Url::from_file_path(&path).unwrap();
    data.image = None;
    data.html = Some(HtmlFragment {
        fragment: format!(
            "<!--<img src='https://ignored.test'>--><img src='data:image/png;base64,{}'><img src='{url}'><img src='data:image/svg+xml,%3Csvg%2F%3E'>",
            STANDARD.encode(image.png())
        ),
        source_url: None,
    });
    let items = image_items(&data);
    assert_eq!(items.len(), 3);
    assert!(matches!(&items[0], ImageItem::Bytes { bytes, .. } if bytes == image.png()));
    assert_eq!(items[1], ImageItem::File(path));
    assert!(matches!(&items[2], ImageItem::Bytes { bytes, .. } if bytes == b"<svg/>"));
}

#[test]
fn web_pages_plain_text_and_unsupported_schemes_are_not_images() {
    let mut data = TransferData {
        text: Some("https://example.org/photo.png".into()),
        html: Some(HtmlFragment {
            fragment: "<a href='https://example.org/a.png'>link</a><img src='javascript:x'><img src='ftp://example.org/photo.png'>".into(),
            source_url: None,
        }),
        ..Default::default()
    };
    for url in [
        None,
        Some("https://example.org/blog?q=p.png"),
        Some("ftp://example.org/a.png"),
    ] {
        data.url = url.map(str::to_owned);
        assert!(image_items(&data).is_empty());
    }
    data.url = Some("https://example.org/photo.JPEG?size=large".into());
    assert!(matches!(&image_items(&data)[..], [ImageItem::Remote(_)]));
}

#[test]
fn hover_counts_only_one_representation_and_skips_web_text_selections() {
    let mut kinds = DropKinds {
        text: true,
        ..Default::default()
    };
    assert_eq!(hover_count(kinds, &[], &[]), 0);
    kinds.html = true;
    assert_eq!(hover_count(kinds, &[], &[]), 0);
    kinds.url = true;
    assert_eq!(hover_count(kinds, &[], &[]), 1);
    kinds.images = true;
    assert_eq!(hover_count(kinds, &[], &[]), 1);
    kinds.files = true;
    let names = ["a.png".into(), "b.JpG".into()];
    assert_eq!(hover_count(kinds, &[], &names), 2);
    assert_eq!(hover_count(kinds, &["one.webp".into()], &names), 1);
    assert_eq!(
        hover_count(kinds, &["one.webp".into(), "two.txt".into()], &names),
        0
    );
    let files = DropKinds {
        files: true,
        ..Default::default()
    };
    assert_eq!(hover_count(files, &[], &names), 2);
    assert_eq!(hover_count(files, &[], &["brief.pdf".into()]), 0);
}
