# Windows specialty surfaces

## HTML preview

Create a `WebSurface` on the thread that owns the desktop HWND when an HTML tab enters preview. Pass the current editor text and the optional on-disk path to `show_html`. Set the preview's client rectangle in physical pixels. The browser stays hidden until the host supplies a visible rectangle. Hide it while native popups or dialogs cover the editor. Drop it when the preview closes. The wake callback schedules processing of `take_action` and `take_error` on the native UI thread.

Each buffer loads from a separate virtual HTTPS origin without a local server. WebView2 disables ordinary page scripts and host messaging, rejects other navigation, downloads and permissions, and serves the editor buffer directly. The renderer can request images and fonts beneath the saved file's canonical directory. The host may pass the workspace root through `show_html_in_project` to allow relative references to parent and sibling directories inside that project. Each local request checks its resource context, path and MIME type. Paths outside the authorized directory, reparse points beneath it, UNC paths and external URLs are unavailable. The response reader caps a local asset at 64 MiB. Empty or unsaved documents can still display inline styles and data images.

The browser context menu keeps clipboard and selection commands. Ctrl+/ requests the native source editor. Ctrl+W and Ctrl+Page Up or Page Down go to the native tab controls. Hiding or closing a focused preview transfers focus to its native parent window.

Generated NoteBoard HTML also gets the existing export enhancement from one URL allowed by the response's CSP. Authored scripts stay blocked. The in-app viewer hides the export page's own print and download controls.

## Stable specialty editors and print

`SpecialtySurface` creates a clipping child HWND and launches the adjacent `noteboard.exe` on activation. A development build may supply an absolute path to that executable. The Tauri host builds its dedicated window under the supplied HWND. Native placement uses client-relative physical pixels. Inactive tabs keep their host hidden so the stable editor can retain state. Send `request_close` and keep the surface until `has_exited` indicates the stable window has handled its close flow. When the user chooses to keep editing, `take_close_cancelled` releases the native close request and the tab stays open.

`open_document` passes either an absolute document path or a supported untitled filename, plus a per-child reply path. The editor atomically publishes the new path in `document.json` after saving a new file or staging a copy. The desktop checks `take_saved_path` on notification and again on exit before committing the session. Image files still use an absolute path. The print invocation pipes a JSON snapshot with `title`, `path`, `kind` and `source`. Print receives the current editor contents and uses the original path to resolve resources. Markdown and NoteBoard file opens use the native editor.

An update reviews open specialty views one at a time. An authenticated host window property carries the review token and action. The companion acknowledges readiness after installing its close handler. The host sends the prepare, abort and commit actions through the existing window-close notification. Replies include the same review token so delayed replies cannot approve a later review.

During preparation a dirty editor can save, defer discarding, or cancel the update. A cancellation resumes every prepared editor with its in-memory state. Saved embedded images enter the parent document's normal edit transaction before the parent is reviewed for saving. Image suspension writes the recoverable draft, and print or export views wait for active operations with a cancel-update control. After approval of all windows, commit releases the prepared companions.

## Verification

```powershell
cargo test --manifest-path native/Cargo.toml -p noteboard-web-surface
cargo test --manifest-path native/Cargo.toml -p noteboard-web-surface -- --ignored
```

The second command uses the installed WebView2 runtime in the Windows desktop session to validate unsaved HTML, relative images, path confinement, script isolation and the enhanced export carousel.
