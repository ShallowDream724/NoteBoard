use std::{
    cell::{Cell, OnceCell, RefCell},
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    rc::{Rc, Weak},
};

use webview2_com::{
    AcceleratorKeyPressedEventHandler, CoTaskMemPWSTR, ContextMenuRequestedEventHandler,
    CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
    DownloadStartingEventHandler, ExecuteScriptCompletedHandler, FocusChangedEventHandler,
    LaunchingExternalUriSchemeEventHandler,
    Microsoft::Web::WebView2::Win32::*, MoveFocusRequestedEventHandler,
    NavigationCompletedEventHandler, NavigationStartingEventHandler,
    NewWindowRequestedEventHandler, PermissionRequestedEventHandler, ProcessFailedEventHandler,
    WebResourceRequestedEventHandler,
};
use windows::{
    Win32::{
        Foundation::{E_FAIL, E_POINTER, HWND, RECT},
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize, IStream},
            Threading::GetCurrentThreadId,
        },
        UI::{
            Input::KeyboardAndMouse::{
                GetKeyState, SetFocus, VK_CONTROL, VK_LWIN, VK_MENU, VK_NEXT, VK_OEM_2, VK_PRIOR,
                VK_P, VK_RWIN, VK_SHIFT, VK_W,
            },
            Shell::SHCreateMemStream,
            WindowsAndMessaging::{
                DestroyWindow, GetWindowThreadProcessId, IsWindow, SW_HIDE, SW_SHOWNA,
                SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos, ShowWindow,
            },
        },
    },
    core::{Error, HSTRING, Interface, PCWSTR, PWSTR, Result as WindowsResult, w},
};

use crate::document::{PreviewDocument, ResourceKind, SCRIPT_NOTICE_PROBE};
use crate::{OverlayHost, host};

const RESPONSE_HEADERS: &str = "Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nX-DNS-Prefetch-Control: off\r\nReferrer-Policy: no-referrer\r\n";

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PreviewBounds {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl PreviewBounds {
    fn rect(self) -> RECT {
        RECT {
            left: self.x,
            top: self.y,
            right: self.x.saturating_add(self.width.max(0)),
            bottom: self.y.saturating_add(self.height.max(0)),
        }
    }

    fn has_area(self) -> bool {
        self.width > 0 && self.height > 0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PreviewAction {
    ShowSource,
    CloseTab,
    PreviousTab,
    NextTab,
    QuickOpen,
    CommandPalette,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScriptNotice {
    Canvas,
    EmptyBody,
}

/// A WebView2 controller parented to the native editor's HWND. All methods
/// must be called on the HWND's UI thread, which must keep pumping messages.
pub struct WebSurface {
    state: Rc<SurfaceState>,
    clip: host::Clip,
}

impl WebSurface {
    /// Begin creating the controller after the user enters an HTML preview.
    /// The wake callback schedules native UI work without running it inline.
    pub fn new(hwnd: isize, wake: impl Fn() + 'static) -> Result<Self, String> {
        let parent = HWND(hwnd as *mut _);
        let owner = unsafe { GetWindowThreadProcessId(parent, None) };
        if owner == 0 || owner != unsafe { GetCurrentThreadId() } {
            return Err("HTML 预览需要当前 UI 线程的有效窗口".into());
        }
        ensure_apartment().map_err(|error| error.to_string())?;

        let state = Rc::new(SurfaceState {
            parent,
            host: host::create_host(parent, PreviewBounds::default()).map_err(|e| e.to_string())?,
            wake: Box::new(wake),
            bounds: Cell::new(PreviewBounds::default()),
            visible: Cell::new(false),
            browser_focused: Cell::new(false),
            active: RefCell::new(None),
            document: RefCell::new(None),
            pending_navigation: Cell::new(false),
            navigation_id: Cell::new(None),
            script_notice: Cell::new(None),
            action: Cell::new(None),
            error: RefCell::new(None),
        });
        let surface = Self { state, clip: host::Clip::default() };
        start_webview(&surface.state).map_err(|error| error.to_string())?;
        Ok(surface)
    }

    pub fn overlay_host(&mut self) -> Option<OverlayHost<'_>> {
        (self.state.visible.get() && self.state.active.borrow().is_some()).then(|| OverlayHost {
            hwnd: self.state.host,
            bounds: self.state.bounds.get(),
            clip: &mut self.clip,
        })
    }

    /// Display the in-memory editor buffer. The optional saved path supplies
    /// the base directory for local images and fonts.
    pub fn show_html(&self, saved_path: Option<&Path>, source: &str) -> Result<(), String> {
        self.show_html_in_project(saved_path, None, source)
    }

    /// Display the editor buffer with image and font access beneath the
    /// supplied project root when it contains the document directory.
    pub fn show_html_in_project(
        &self,
        saved_path: Option<&Path>,
        project_root: Option<&Path>,
        source: &str,
    ) -> Result<(), String> {
        if source.len() > u32::MAX as usize {
            return Err("HTML 源码超出预览引擎可加载的大小".into());
        }
        let document = Rc::new(PreviewDocument::new(saved_path, project_root, source));
        self.state.script_notice.set(None);
        self.state.document.replace(Some(document.clone()));
        if let Some(active) = self.state.active() {
            self.state
                .navigate(&active, &document)
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    /// Set bounds in physical pixels relative to the HWND client area.
    pub fn set_bounds(&self, bounds: PreviewBounds) -> Result<(), String> {
        if self.state.bounds.replace(bounds) != bounds {
            self.state
                .apply_placement()
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    pub fn set_visible(&self, visible: bool) -> Result<(), String> {
        if !visible {
            self.state.restore_focus();
        }
        if self.state.visible.replace(visible) != visible {
            self.state
                .apply_placement()
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    pub fn notify_parent_position_changed(&self) -> Result<(), String> {
        if let Some(active) = self.state.active() {
            unsafe { active.controller.NotifyParentWindowPositionChanged() }
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    pub fn take_action(&self) -> Option<PreviewAction> {
        self.state.action.take()
    }

    pub fn take_error(&self) -> Option<String> {
        self.state.error.borrow_mut().take()
    }

    pub fn script_notice(&self) -> Option<ScriptNotice> {
        self.state.script_notice.get()
    }
}

impl Drop for WebSurface {
    fn drop(&mut self) {
        self.state.restore_focus();
        // Take the controller before closing it so synchronous callbacks do
        // not observe a borrowed RefCell or try to re-use a closing view.
        let active = self.state.active.borrow_mut().take();
        drop(active);
        unsafe { let _ = DestroyWindow(self.state.host); }
    }
}

struct SurfaceState {
    parent: HWND,
    host: HWND,
    wake: Box<dyn Fn()>,
    bounds: Cell<PreviewBounds>,
    visible: Cell<bool>,
    browser_focused: Cell<bool>,
    active: RefCell<Option<Rc<ActiveView>>>,
    document: RefCell<Option<Rc<PreviewDocument>>>,
    pending_navigation: Cell<bool>,
    navigation_id: Cell<Option<u64>>,
    script_notice: Cell<Option<ScriptNotice>>,
    action: Cell<Option<PreviewAction>>,
    error: RefCell<Option<String>>,
}

impl SurfaceState {
    fn active(&self) -> Option<Rc<ActiveView>> {
        self.active.borrow().clone()
    }

    fn document(&self) -> Option<Rc<PreviewDocument>> {
        self.document.borrow().clone()
    }

    fn report_error(&self, error: Error) {
        self.error.replace(Some(error.to_string()));
        (self.wake)();
    }

    fn apply_placement(&self) -> WindowsResult<()> {
        if let Some(active) = self.active() {
            let bounds = self.bounds.get();
            unsafe {
                let visible = self.visible.get() && bounds.has_area();
                SetWindowPos(
                    self.host, None, bounds.x, bounds.y, bounds.width.max(0), bounds.height.max(0),
                    SWP_NOACTIVATE | SWP_NOZORDER,
                )?;
                let local = PreviewBounds { x: 0, y: 0, ..bounds };
                active.controller.SetBounds(local.rect())?;
                active.controller.SetIsVisible(visible)?;
                let _ = ShowWindow(self.host, if visible { SW_SHOWNA } else { SW_HIDE });
            }
        }
        Ok(())
    }

    fn navigate(&self, active: &ActiveView, document: &PreviewDocument) -> WindowsResult<()> {
        self.pending_navigation.set(true);
        self.navigation_id.set(None);
        let result = unsafe { active.webview.Navigate(&HSTRING::from(document.url())) };
        if result.is_err() {
            self.pending_navigation.set(false);
        }
        result
    }

    fn restore_focus(&self) {
        if self.browser_focused.replace(false) && unsafe { IsWindow(Some(self.parent)) }.as_bool() {
            let _ = unsafe { SetFocus(Some(self.parent)) };
        }
    }
}

struct ActiveView {
    controller: ICoreWebView2Controller,
    webview: ICoreWebView2,
}

impl Drop for ActiveView {
    fn drop(&mut self) {
        let _ = unsafe { self.controller.Close() };
    }
}

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

thread_local! {
    // Keep the thread's apartment alive through completion of an in-flight
    // asynchronous creation, even after the user closes its preview.
    static APARTMENT: OnceCell<Apartment> = const { OnceCell::new() };
}

fn ensure_apartment() -> WindowsResult<()> {
    APARTMENT.with(|apartment| {
        if apartment.get().is_none() {
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
            let _ = apartment.set(Apartment);
        }
        Ok(())
    })
}

fn start_webview(state: &Rc<SurfaceState>) -> WindowsResult<()> {
    let user_dir = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .ok_or_else(|| Error::new(E_FAIL, "无法定位 HTML 预览运行目录"))?
        .join("NoteBoard")
        .join("WebView2Preview");
    let user_dir: Vec<u16> = user_dir.as_os_str().encode_wide().chain(Some(0)).collect();
    let owner = Rc::downgrade(state);
    let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
        move |result, environment| {
            let Some(state) = owner.upgrade() else {
                return Ok(());
            };
            let result = result.and_then(|_| {
                let environment = environment.ok_or_else(|| Error::from_hresult(E_POINTER))?;
                start_controller(&state, &environment)
            });
            if let Err(error) = result {
                state.report_error(error);
            }
            Ok(())
        },
    ));
    unsafe {
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            PCWSTR(user_dir.as_ptr()),
            None,
            &handler,
        )
    }
}

fn start_controller(
    state: &Rc<SurfaceState>,
    environment: &ICoreWebView2Environment,
) -> WindowsResult<()> {
    let owner = Rc::downgrade(state);
    let callback_environment = environment.clone();
    let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
        move |result, controller| {
            let Some(state) = owner.upgrade() else {
                if let Some(controller) = controller {
                    let _ = unsafe { controller.Close() };
                }
                return Ok(());
            };
            let result = result.and_then(|_| {
                let controller = controller.ok_or_else(|| Error::from_hresult(E_POINTER))?;
                attach_controller(&state, &callback_environment, controller)
            });
            if let Err(error) = result {
                state.report_error(error);
            } else {
                (state.wake)();
            }
            Ok(())
        },
    ));
    let environment: ICoreWebView2Environment10 = environment.cast()?;
    unsafe {
        let options = environment.CreateCoreWebView2ControllerOptions()?;
        options.SetIsInPrivateModeEnabled(true)?;
        environment.CreateCoreWebView2ControllerWithOptions(state.host, &options, &handler)
    }
}

fn attach_controller(
    state: &Rc<SurfaceState>,
    environment: &ICoreWebView2Environment,
    controller: ICoreWebView2Controller,
) -> WindowsResult<()> {
    let webview = match unsafe { controller.CoreWebView2() } {
        Ok(webview) => webview,
        Err(error) => {
            let _ = unsafe { controller.Close() };
            return Err(error);
        }
    };
    let active = Rc::new(ActiveView {
        controller,
        webview,
    });
    unsafe { active.controller.SetIsVisible(false)? };
    restrict_browser(state, &active.webview)?;
    serve_preview_requests(state, environment, &active.webview)?;
    attach_focus_handlers(state, &active.controller)?;
    restrict_context_menu(&active.webview)?;

    state.active.replace(Some(active.clone()));
    let result = state.apply_placement().and_then(|()| {
        if let Some(document) = state.document() {
            state.navigate(&active, &document)?;
        }
        Ok(())
    });
    if result.is_err() {
        let failed = state.active.borrow_mut().take();
        drop(failed);
    }
    result
}

fn restrict_browser(state: &Rc<SurfaceState>, webview: &ICoreWebView2) -> WindowsResult<()> {
    let owner = Rc::downgrade(state);
    let main_navigation = NavigationStartingEventHandler::create(Box::new(move |webview, args| {
        if let Some(args) = args {
            let mut uri = PWSTR::null();
            // Cancel as a default even if the URL cannot be read.
            unsafe { args.SetCancel(true)? };
            unsafe { args.Uri(&mut uri)? };
            let uri = CoTaskMemPWSTR::from(uri).to_string();
            if let (Some(state), Some(webview)) = (owner.upgrade(), webview) {
                if let Some(document) = state.document().filter(|document| {
                    state.pending_navigation.get() && document.permits_navigation(&uri)
                }) {
                    let mut id = 0;
                    unsafe {
                        args.NavigationId(&mut id)?;
                        webview
                            .Settings()?
                            .SetIsScriptEnabled(document.has_enhancement())?;
                        args.SetCancel(false)?;
                    }
                    state.pending_navigation.set(false);
                    state.navigation_id.set(Some(id));
                }
            }
        }
        Ok(())
    }));
    let owner = Rc::downgrade(state);
    let navigation_completed = NavigationCompletedEventHandler::create(Box::new(move |webview, args| {
        if let (Some(state), Some(args)) = (owner.upgrade(), args) {
            let mut id = 0;
            unsafe { args.NavigationId(&mut id)? };
            if state.navigation_id.get() == Some(id) {
                state.navigation_id.set(None);
                let mut succeeded = Default::default();
                unsafe { args.IsSuccess(&mut succeeded)? };
                if succeeded.as_bool() {
                    if let (Some(webview), Some(document)) = (webview, state.document())
                        && !document.has_enhancement()
                    {
                        check_script_notice(&state, &document, &webview);
                    }
                } else {
                    let mut status = COREWEBVIEW2_WEB_ERROR_STATUS::default();
                    unsafe { args.WebErrorStatus(&mut status)? };
                    state.report_error(Error::new(
                        E_FAIL,
                        format!("HTML 预览加载失败（{}）", status.0),
                    ));
                }
            }
        }
        Ok(())
    }));
    let frame_navigation = NavigationStartingEventHandler::create(Box::new(|_, args| {
        if let Some(args) = args {
            unsafe { args.SetCancel(true)? };
        }
        Ok(())
    }));
    let popup = NewWindowRequestedEventHandler::create(Box::new(|_, args| {
        if let Some(args) = args {
            unsafe { args.SetHandled(true)? };
        }
        Ok(())
    }));
    let permission = PermissionRequestedEventHandler::create(Box::new(|_, args| {
        if let Some(args) = args {
            unsafe { args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)? };
        }
        Ok(())
    }));
    let download = DownloadStartingEventHandler::create(Box::new(|_, args| {
        if let Some(args) = args {
            unsafe {
                args.SetCancel(true)?;
                args.SetHandled(true)?;
            }
        }
        Ok(())
    }));
    let launch = LaunchingExternalUriSchemeEventHandler::create(Box::new(|_, args| {
        if let Some(args) = args {
            unsafe { args.SetCancel(true)? };
        }
        Ok(())
    }));
    let owner = Rc::downgrade(state);
    let process_failed = ProcessFailedEventHandler::create(Box::new(move |_, _| {
        if let Some(state) = owner.upgrade() {
            state.report_error(Error::new(E_FAIL, "HTML 预览进程异常"));
        }
        Ok(())
    }));

    unsafe {
        let settings = webview.Settings()?;
        settings.SetIsScriptEnabled(false)?;
        settings.SetIsWebMessageEnabled(false)?;
        settings.SetAreHostObjectsAllowed(false)?;
        settings.SetAreDevToolsEnabled(false)?;
        settings.SetAreDefaultScriptDialogsEnabled(false)?;
        settings.SetIsStatusBarEnabled(false)?;
        settings
            .cast::<ICoreWebView2Settings3>()?
            .SetAreBrowserAcceleratorKeysEnabled(false)?;

        webview.add_NavigationStarting(&main_navigation, &mut 0)?;
        webview.add_NavigationCompleted(&navigation_completed, &mut 0)?;
        webview.add_FrameNavigationStarting(&frame_navigation, &mut 0)?;
        webview.add_NewWindowRequested(&popup, &mut 0)?;
        webview.add_PermissionRequested(&permission, &mut 0)?;
        webview
            .cast::<ICoreWebView2_4>()?
            .add_DownloadStarting(&download, &mut 0)?;
        webview
            .cast::<ICoreWebView2_18>()?
            .add_LaunchingExternalUriScheme(&launch, &mut 0)?;
        webview.add_ProcessFailed(&process_failed, &mut 0)?;
    }
    Ok(())
}

fn check_script_notice(
    state: &Rc<SurfaceState>,
    document: &Rc<PreviewDocument>,
    webview: &ICoreWebView2,
) {
    let owner = Rc::downgrade(state);
    let document = Rc::downgrade(document);
    let on_result = ExecuteScriptCompletedHandler::create(Box::new(move |result, value| {
        let (Some(state), Some(document)) = (owner.upgrade(), document.upgrade()) else {
            return Ok(());
        };
        if result.is_ok()
            && state.document().is_some_and(|current| Rc::ptr_eq(&current, &document))
        {
            let notice = match value.as_str() {
                r#""canvas""# => Some(ScriptNotice::Canvas),
                r#""empty-body""# => Some(ScriptNotice::EmptyBody),
                _ => None,
            };
            if state.script_notice.replace(notice) != notice {
                (state.wake)();
            }
        }
        Ok(())
    }));
    // Host-initiated ExecuteScript can inspect the DOM even when page
    // scripting is disabled. It runs this fixed probe with CSP unchanged.
    let _ = unsafe { webview.ExecuteScript(&HSTRING::from(SCRIPT_NOTICE_PROBE), &on_result) };
}

fn serve_preview_requests(
    state: &Rc<SurfaceState>,
    environment: &ICoreWebView2Environment,
    webview: &ICoreWebView2,
) -> WindowsResult<()> {
    let owner = Rc::downgrade(state);
    let environment = environment.clone();
    let handler = WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()) };
        // Install a deny response first so a failed parse or a closed view
        // never falls through to the network.
        respond(
            &environment,
            &args,
            None,
            403,
            "Forbidden",
            RESPONSE_HEADERS,
        )?;
        let Some(document) = owner.upgrade().and_then(|state| state.document()) else {
            return Ok(());
        };
        let request = unsafe { args.Request()? };
        let mut method = PWSTR::null();
        let mut uri = PWSTR::null();
        let mut context = COREWEBVIEW2_WEB_RESOURCE_CONTEXT::default();
        unsafe { request.Method(&mut method)? };
        if CoTaskMemPWSTR::from(method).to_string() != "GET" {
            return Ok(());
        }
        unsafe {
            request.Uri(&mut uri)?;
            args.ResourceContext(&mut context)?;
        }
        let uri = CoTaskMemPWSTR::from(uri).to_string();
        if context == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT && uri == document.url() {
            let headers = format!(
                "{RESPONSE_HEADERS}Content-Type: text/html; charset=utf-8\r\nContent-Security-Policy: {}\r\n",
                document.csp(),
            );
            return respond(
                &environment,
                &args,
                Some(document.html()),
                200,
                "OK",
                &headers,
            );
        }
        if context == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT {
            if let Some(script) = document.enhancement_at(&uri) {
                let headers =
                    format!("{RESPONSE_HEADERS}Content-Type: text/javascript; charset=utf-8\r\n");
                return respond(&environment, &args, Some(script), 200, "OK", &headers);
            }
        }
        let kind = match context {
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE => ResourceKind::Image,
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT => ResourceKind::Font,
            _ => return Ok(()),
        };
        if let Some((mime, bytes)) = document.read_asset(&uri, kind) {
            let headers = format!(
                "{RESPONSE_HEADERS}Content-Type: {mime}\r\nAccess-Control-Allow-Origin: *\r\nContent-Security-Policy: sandbox; default-src 'none'\r\n"
            );
            respond(&environment, &args, Some(&bytes), 200, "OK", &headers)?;
        }
        Ok(())
    }));
    unsafe {
        webview
            .cast::<ICoreWebView2_22>()?
            .AddWebResourceRequestedFilterWithRequestSourceKinds(
                w!("*"),
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
            )?;
        webview.add_WebResourceRequested(&handler, &mut 0)?;
    }
    Ok(())
}

fn respond(
    environment: &ICoreWebView2Environment,
    args: &ICoreWebView2WebResourceRequestedEventArgs,
    content: Option<&[u8]>,
    status: i32,
    reason: &str,
    headers: &str,
) -> WindowsResult<()> {
    let stream = match content {
        Some(content) => Some(
            unsafe { SHCreateMemStream(Some(content)) }
                .ok_or_else(|| Error::from_hresult(E_FAIL))?,
        ),
        None => None,
    };
    unsafe {
        let response = environment.CreateWebResourceResponse(
            stream.as_ref().map(|stream: &IStream| stream),
            status,
            &HSTRING::from(reason),
            &HSTRING::from(headers),
        )?;
        args.SetResponse(&response)
    }
}

fn attach_focus_handlers(
    state: &Rc<SurfaceState>,
    controller: &ICoreWebView2Controller,
) -> WindowsResult<()> {
    let got_focus = focus_handler(Rc::downgrade(state), true);
    let lost_focus = focus_handler(Rc::downgrade(state), false);
    let owner = Rc::downgrade(state);
    let move_focus = MoveFocusRequestedEventHandler::create(Box::new(move |_, args| {
        if let (Some(state), Some(args)) = (owner.upgrade(), args) {
            unsafe { args.SetHandled(true)? };
            state.restore_focus();
        }
        Ok(())
    }));
    let owner = Rc::downgrade(state);
    let accelerator = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
        let (Some(state), Some(args)) = (owner.upgrade(), args) else {
            return Ok(());
        };
        if let Some(action) = preview_accelerator(&args)?.filter(|_| state.visible.get()) {
            unsafe { args.SetHandled(true)? };
            state.action.set(Some(action));
            (state.wake)();
        }
        Ok(())
    }));
    unsafe {
        controller.add_GotFocus(&got_focus, &mut 0)?;
        controller.add_LostFocus(&lost_focus, &mut 0)?;
        controller.add_MoveFocusRequested(&move_focus, &mut 0)?;
        controller.add_AcceleratorKeyPressed(&accelerator, &mut 0)?;
    }
    Ok(())
}

fn focus_handler(
    state: Weak<SurfaceState>,
    focused: bool,
) -> ICoreWebView2FocusChangedEventHandler {
    FocusChangedEventHandler::create(Box::new(move |_, _| {
        if let Some(state) = state.upgrade() {
            state.browser_focused.set(focused);
        }
        Ok(())
    }))
}

fn preview_accelerator(
    args: &ICoreWebView2AcceleratorKeyPressedEventArgs,
) -> WindowsResult<Option<PreviewAction>> {
    let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
    let mut physical = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
    let mut key = 0;
    unsafe {
        args.KeyEventKind(&mut kind)?;
        if !matches!(
            kind,
            COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN | COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
        ) {
            return Ok(None);
        }
        args.PhysicalKeyStatus(&mut physical)?;
        args.VirtualKey(&mut key)?;
    }
    if physical.WasKeyDown.as_bool()
        || unsafe { GetKeyState(VK_CONTROL.0.into()) >= 0 }
        || [VK_LWIN, VK_RWIN]
            .iter()
            .any(|key| unsafe { GetKeyState(key.0.into()) < 0 })
    {
        return Ok(None);
    }
    let alt = unsafe { GetKeyState(VK_MENU.0.into()) < 0 };
    let shift = unsafe { GetKeyState(VK_SHIFT.0.into()) < 0 };
    if key == u32::from(VK_P.0) {
        return Ok(match (alt, shift) {
            (true, false) => Some(PreviewAction::QuickOpen),
            (false, true) => Some(PreviewAction::CommandPalette),
            _ => None,
        });
    }
    if alt || shift {
        return Ok(None);
    }
    // Chromium reports the physical slash key on other keyboard layouts.
    if physical.ScanCode == 0x35 && !physical.IsExtendedKey.as_bool() {
        key = u32::from(VK_OEM_2.0);
    }
    Ok([
        (VK_OEM_2, PreviewAction::ShowSource),
        (VK_W, PreviewAction::CloseTab),
        (VK_PRIOR, PreviewAction::PreviousTab),
        (VK_NEXT, PreviewAction::NextTab),
    ]
    .into_iter()
    .find_map(|(shortcut, action)| (u32::from(shortcut.0) == key).then_some(action)))
}

fn restrict_context_menu(webview: &ICoreWebView2) -> WindowsResult<()> {
    let menu = ContextMenuRequestedEventHandler::create(Box::new(|_, args| {
        if let Some(args) = args {
            unsafe {
                args.SetHandled(true)?;
                let items = args.MenuItems()?;
                let mut count = 0;
                items.Count(&mut count)?;
                let mut remaining = 0;
                for index in (0..count).rev() {
                    let item = items.GetValueAtIndex(index)?;
                    let mut name = PWSTR::null();
                    item.Name(&mut name)?;
                    let name = CoTaskMemPWSTR::from(name).to_string();
                    if matches!(name.as_str(), "copy" | "copyImage" | "selectAll") {
                        remaining += 1;
                    } else {
                        items.RemoveValueAtIndex(index)?;
                    }
                }
                if remaining != 0 {
                    args.SetHandled(false)?;
                }
            }
        }
        Ok(())
    }));
    unsafe {
        webview
            .cast::<ICoreWebView2_11>()?
            .add_ContextMenuRequested(&menu, &mut 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs, thread,
        time::{Duration, Instant},
    };
    use webview2_com::ExecuteScriptCompletedHandler;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW,
        TranslateMessage, WS_OVERLAPPEDWINDOW,
    };

    #[test]
    #[ignore = "requires the installed Windows WebView2 runtime and a desktop session"]
    fn loads_unsaved_html_and_isolates_export_runtime_from_authored_scripts() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("笔记项目");
        let section = root.join("文档 章节");
        fs::create_dir_all(&section).unwrap();
        let save_path = section.join("当前预览.html");
        let image = "<svg xmlns='http://www.w3.org/2000/svg' width='22' height='18'/>";
        fs::write(&save_path, "<body>saved buffer").unwrap();
        fs::write(section.join("同级 图片.svg"), image).unwrap();
        fs::write(root.join("上级 图片.svg"), image).unwrap();
        fs::write(temp.path().join("根外 图片.svg"), image).unwrap();
        let hwnd = unsafe {
            CreateWindowExW(
                Default::default(),
                w!("STATIC"),
                w!("NoteBoard HTML preview smoke"),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                600,
                400,
                None,
                None,
                None,
                None,
            )
            .unwrap()
        };
        let surface = WebSurface::new(hwnd.0 as isize, || {}).unwrap();
        surface
            .set_bounds(PreviewBounds {
                x: 0,
                y: 0,
                width: 600,
                height: 400,
            })
            .unwrap();
        pump_until(|| {
            if let Some(error) = surface.take_error() {
                panic!("WebView2 startup failed: {error}");
            }
            surface.state.active().is_some()
        });
        let active = surface.state.active().unwrap();
        let loaded = Rc::new(Cell::new(false));
        let navigation = loaded.clone();
        let on_navigation = NavigationCompletedEventHandler::create(Box::new(move |_, args| {
            if let Some(args) = args {
                let mut succeeded = Default::default();
                unsafe { args.IsSuccess(&mut succeeded)? };
                navigation.set(succeeded.as_bool());
            }
            Ok(())
        }));
        unsafe {
            active
                .webview
                .add_NavigationCompleted(&on_navigation, &mut 0)
        }
        .unwrap();
        surface
            .show_html_in_project(
                Some(&save_path),
                Some(&root),
                r#"<!doctype html><body data-contents="unsaved buffer">
          <img id="local" src="同级 图片.svg" onload="document.body.dataset.ran = 'yes'">
          <img id="upper" src="../上级%20图片.svg">
          <img id="outside" src="../../根外 图片.svg">
          <script>document.body.dataset.ran = 'yes'</script>
        "#,
            )
            .unwrap();
        pump_until(|| loaded.get());

        let inspect = w!("document.body.dataset.contents === 'unsaved buffer' && \
            local.naturalWidth === 22 && upper.naturalWidth === 22 && outside.naturalWidth === 0 && !document.body.dataset.ran");
        assert_eq!(inspect_document(&active.webview, inspect), "true");

        // Same generated head and carousel DOM as the stable export smoke.
        loaded.set(false);
        surface
            .show_html(
                Some(&save_path),
                r#"<!doctype html>
<html lang="zh-CN" data-noteboard-export><head>
<script>window.__authoredScriptRan = true</script>
</head><body>
<nav class="export-page-actions"><button data-page-print>打印</button></nav>
<main id="document"><div class="export-image-carousel">
<div class="export-image-slot"><img src="同级 图片.svg" alt="甲"></div>
<div class="export-image-slot"><img src="同级 图片.svg" alt="乙"></div>
</div></main>
</body></html>"#,
            )
            .unwrap();
        pump_until(|| loaded.get());
        let inspect_export = w!("(() => {
          document.querySelector('.export-carousel-controls button[aria-label=下一张]')?.click();
          return [
            document.compatMode,
            window.__authoredScriptRan === true,
            document.querySelector('.export-image-slot[data-current] img')?.alt,
            getComputedStyle(document.querySelector('.export-page-actions')).display
          ];
        })()");
        assert_eq!(
            inspect_document(&active.webview, inspect_export),
            "[\"CSS1Compat\",false,\"乙\",\"none\"]"
        );

        drop(active);
        drop(surface);
        unsafe { DestroyWindow(hwnd) }.unwrap();
    }

    fn inspect_document(webview: &ICoreWebView2, inspect: PCWSTR) -> String {
        let result = Rc::new(RefCell::new(None));
        let captured = result.clone();
        let on_execute = ExecuteScriptCompletedHandler::create(Box::new(move |status, output| {
            status?;
            captured.replace(Some(output));
            Ok(())
        }));
        unsafe { webview.ExecuteScript(inspect, &on_execute) }.unwrap();
        pump_until(|| result.borrow().is_some());
        result.borrow_mut().take().unwrap()
    }

    fn pump_until(mut done: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !done() {
            assert!(Instant::now() < deadline, "timed out waiting for WebView2");
            let mut message = MSG::default();
            unsafe {
                while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
}
