use super::PdfOptions;
use std::{path::Path, sync::{Arc, Mutex}};
use tauri::WebviewWindow;

#[cfg(windows)]
pub fn print(window: &WebviewWindow, path: &Path, options: &PdfOptions, done: impl FnOnce(Result<(), String>) + Send + 'static) -> Result<(), String> {
    use windows61::core::{HSTRING, Interface};
    use webview2_com::{Microsoft::Web::WebView2::Win32::*, PrintToPdfCompletedHandler};
    let (width, height) = options.paper_dimensions_mm().ok_or("无效的 PDF 纸张尺寸")?;
    let path = path.to_string_lossy().into_owned(); let options = options.clone();
    let complete = Arc::new(Mutex::new(Some(done)));
    let fail = complete.clone();
    window.with_webview(move |webview| {
        let invoke = || -> windows61::core::Result<()> { unsafe {
            let core = webview.controller().CoreWebView2()?.cast::<ICoreWebView2_7>()?;
            let settings = webview.environment().cast::<ICoreWebView2Environment6>()?.CreatePrintSettings()?;
            settings.SetPageWidth(width / 25.4)?; settings.SetPageHeight(height / 25.4)?;
            settings.SetScaleFactor(1.0)?;
            let margin = options.horizontal_margin_mm / 25.4;
            let (top, bottom) = options.vertical_margins_mm();
            settings.SetMarginTop(top / 25.4)?; settings.SetMarginBottom(bottom / 25.4)?;
            settings.SetMarginLeft(margin)?; settings.SetMarginRight(margin)?;
            settings.SetShouldPrintBackgrounds(true)?;
            settings.SetShouldPrintHeaderAndFooter(false)?;
            settings.SetHeaderTitle(&HSTRING::from(""))?; settings.SetFooterUri(&HSTRING::from(""))?;
            let completed = complete.clone();
            let handler = PrintToPdfCompletedHandler::create(Box::new(move |result, success| {
                if let Some(done) = completed.lock().unwrap().take() {
                    done(result.map_err(|e| e.to_string()).and_then(|_| if success { Ok(()) } else { Err("PDF 生成失败".into()) }));
                } Ok(())
            }));
            core.PrintToPdf(&HSTRING::from(path), &settings, &handler)
        } };
        if let Err(error) = invoke() { if let Some(done) = fail.lock().unwrap().take() { done(Err(error.to_string())); } }
    }).map_err(|e| e.to_string())
}

#[cfg(not(windows))]
pub fn print(_window: &WebviewWindow, _path: &Path, _options: &PdfOptions, _done: impl FnOnce(Result<(), String>) + Send + 'static) -> Result<(), String> {
    Err("PDF 导出需要 Windows WebView2".into())
}

#[cfg(windows)]
pub(super) async fn show_system_print_dialog(
    window: &WebviewWindow,
    options: &PdfOptions,
    reservation: Arc<super::SystemPrint>,
) -> Result<(), String> {
    use std::sync::atomic::Ordering;
    use webview2_com::{
        ExecuteScriptCompletedHandler,
        Microsoft::Web::WebView2::Win32::{ICoreWebView2_16, COREWEBVIEW2_PRINT_DIALOG_KIND_SYSTEM},
    };
    use windows61::core::{HSTRING, Interface};

    let css = system_print_css(options)?;
    let css = serde_json::to_string(&css).map_err(|error| error.to_string())?;
    let script = format!(r#"(() => {{
        const id = 'nb-system-print-page';
        document.head.querySelector('style#' + id)?.remove();
        const style = document.createElement('style');
        style.id = id;
        style.textContent = {css};
        document.head.append(style);
        const rule = style.sheet?.cssRules[0];
        return Boolean(rule?.style.getPropertyValue('size'));
    }})()"#);
    let (send, mut receive) = tokio::sync::mpsc::unbounded_channel();
    let pending = reservation.clone();
    window.with_webview(move |webview| {
        let completed = send.clone();
        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |status, result| {
            let result = status.map_err(|error| error.to_string()).and_then(|_| {
                if result == "true" { Ok(()) } else { Err("无法应用系统打印样式".into()) }
            });
            let _ = completed.send(result);
            drop(pending);
            Ok(())
        }));
        let started = unsafe { webview.controller().CoreWebView2().and_then(|core| core.ExecuteScript(&HSTRING::from(script), &handler)) };
        if let Err(error) = started { let _ = send.send(Err(error.to_string())); }
    }).map_err(|error| error.to_string())?;
    receive.recv().await.ok_or("打印预览已关闭")??;

    // Post the dialog request separately so WebView2 can finish the script callback.
    let (send, receive) = tokio::sync::oneshot::channel();
    window.with_webview(move |webview| {
        let result = if reservation.0.cancelled.load(Ordering::Acquire) {
            Err("打印预览已关闭".into())
        } else {
            unsafe {
                webview.controller().CoreWebView2()
                    .and_then(|core| core.cast::<ICoreWebView2_16>())
                    .and_then(|core| core.ShowPrintUI(COREWEBVIEW2_PRINT_DIALOG_KIND_SYSTEM))
            }.map_err(|error| error.to_string())
        };
        drop(reservation);
        let _ = send.send(result);
    }).map_err(|error| error.to_string())?;
    receive.await.map_err(|_| "打印预览已关闭".to_string())?
}

#[cfg(any(windows, test))]
pub(super) fn system_print_css(options: &PdfOptions) -> Result<String, String> {
    let (width, height) = options.paper_dimensions_mm().ok_or("无效的 PDF 纸张尺寸")?;
    let (top, bottom) = options.vertical_margins_mm();
    let horizontal = options.horizontal_margin_mm;
    let mut css = format!("@page {{ size: {width}mm {height}mm; margin: {top}mm {horizontal}mm {bottom}mm; ");
    if options.page_numbers {
        let position = &options.page_number_position;
        let content = match options.page_number_style.as_str() {
            "total" => r#"counter(page) " / " counter(pages)"#,
            "dashes" => r#""- " counter(page) " -""#,
            _ => "counter(page)",
        };
        css.push_str(&format!("@{position} {{ content: {content}; font: 9pt Arial, sans-serif; color: #595959; }} "));
    }
    css.push('}');
    Ok(css)
}
