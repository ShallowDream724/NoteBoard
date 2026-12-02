# Native document and image preview

## PDF

The Windows desktop reads PDF directly from a file. A worker hands off the first page dimensions and prioritizes rendering the visible pages. New requests replace the pending viewport, and the worker fills in exact page sizes between visible-page requests. The desktop retains its reading anchor while the sizes arrive so pages above the viewport can change without moving the text under the reader.

The desktop packages PDFium without V8 next to the executable using [the native build script](../../../scripts/build-native-desktop.mjs). PDFium provides the bitmap and text positions in the same page coordinate system, including crop and page rotation. Without the packaged DLL, the Windows PDF renderer provides bitmap viewing. Copy is available for PDFs with an extractable text layer that permit copying. Password-protected files show an open error.

The viewer supports direct page entry, a continuous page list, pointer-centred Ctrl+wheel zoom, and selection and copying across pages. Suspending a pane keeps its zoom and reading anchor while freeing PDF handles, dimensions, and caches.

Place the verified candidate DLL beside the test binaries in `native/target/debug/deps` for the PDFium-specific regression tests.

```powershell
cargo test --locked --manifest-path native/Cargo.toml -p noteboard-preview -- --include-ignored
cargo test --locked --manifest-path native/Cargo.toml -p noteboard-desktop file_preview::pdf -- --include-ignored
```
