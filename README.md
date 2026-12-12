# PDF Translate

A native PDF reader built on the [`hayro`](https://github.com/LaurenzV/hayro)
renderer. Hover a paragraph and its
translation appears *inside the document*, next to the paragraph, set in the same
format as the paragraph it belongs to. Translations come from Mistral's La Plateforme
API (the `vibe:` models, authenticated with `MISTRAL_API_KEY`) or from a local Qwen2.5
ONNX model running in-process through ONNX Runtime — the same setup as
[`~/llm/transcribe`](../transcribe).

```
┌ tab strip ── ⌂ · document tab · + Open ────────────── theme · help · info ─┐
├ mode bar ── Menu │ Read · Outline · Translations · Log ── search, language, │
│             model, zoom                                                   │
│ ┌──┐┌─ page raster ─┐                              ┌─ translation card ─┐ │
│ │  ││   (hayro)     │  ◀── hover a paragraph ──▶   │ same type size and │ │
│ │▐▌││               │   (blue highlight, mark)     │ leading, left or   │ │
│ │  │└───────────────┘                              │ right of the page  │ │
│ └──┘┌ rail ───────────────────────────────────────  └────────────────────┘ │
└──────────────────── pasteboard (gray), pages with a shadow ────────────────┘
```

The chrome — tab strip, mode bar, tool rails, panels, pasteboard, colour palette,
Inter typeface and Lucide icons — is PdfCraft's (`crates/ui-egui/src/theme.rs`,
`chrome.rs`, `widgets.rs`), so the two apps read as one family.

## What it does

* **Reads PDFs natively** — pages are rasterised and their text layer extracted by
  the `hayro` crate (hayro-interpret + vello_cpu), so text
  is available in reading order (columns, RTL and vertical CJK included).
* **Paragraphs, not pages** — the text layer is grouped into paragraphs by type size,
  leading, indentation and short last lines. A bold run-in heading and a line wrapped
  beside a drop cap stay with their paragraph; each paragraph keeps its box, type size
  and line spacing.
* **Hover → translation** — the sentence under the pointer (every paragraph of a run
  that a column break cut in two) is marked in the margin and its card is shown **on the
  side of the paragraph that has the most room** (left or right of
  the page). The translation is set at the paragraph's own size, leading and typeface
  family (serif, sans or mono, from the document's fonts), and a bold run-in heading
  such as *Müller:* stays bold — so it reads like the paragraph it translates.
* **Marked when translated** — a translated sentence carries an accent bar in the
  margin; the sentence under the pointer, still to be translated, carries the same bar
  in a second colour, so "done" and "about to be done" never look alike.
* **PdfCraft's chrome** — tab strip, mode bar, tool rails and a pasteboard with white,
  shadowed pages; light, dark or system theme; and a command palette on Ctrl+K. The right
  rail opens a panel: **Outline** (click a bookmark to jump), **Translations** and
  **Log**. The Translations panel reads in document order: each paragraph's translation
  is set in the document's own face at page size, the source quoted below it in small
  type, and entries on the same page share one page heading. A row highlights under the
  pointer and a click jumps to its page; the filter narrows the list.
* **Several documents** — each PDF opens in its own tab (name a file per argument, or
  use **Open…**); the tabs switch with a click or Ctrl+Tab, close with the `x` or
  Ctrl+W, and every one keeps its own place. The documents open at exit, and the page
  each was on, are restored the next time the app starts.
* **Request one sentence** — click a paragraph to translate the sentence it belongs to. A
  sentence that runs on past the paragraph break — into the paragraph below, or the one at
  the top of the next column — is translated whole, not cut at the break. Nothing is
  translated until you ask.
* **Page layout, shown on demand** — the page's columns and the text region in each are
  worked out from the text layer; **Ctrl+Shift+L** (or the layout button in the mode bar)
  draws them over the page, so a column or a region that was read wrongly is visible at a
  glance. The same model tells the selection where a sentence carries on: a paragraph at a
  column top may continue the column before it, and the first paragraph of a page may
  continue the last sentence of the page before.
* **Live stage** — while a request runs, a small animated chip next to the
  paragraph says what is happening: `queued`, `loading the model…`, `translating…`.
  The same stage is shown inside the card.
* **The card keeps the paragraph's measure** — its text column is exactly as wide as the
  paragraph it translates (the popup adds only its own padding around it), and it closes
  as soon as the pointer leaves it.
* **Cache** — every translation is written to disk and reused; opening the same
  PDF again (or another reader) never asks the model twice.

## Screenshot

![PDF Translate: hovering a paragraph shows its translation beside it, in the document's own type](doc/Screenshot_20261010_122823.jpeg)

## Requirements

* Rust (edition 2021) with a toolchain at least `1.92` (the `hayro` crate's
  `rust-version`) — the package declares `rust-version = "1.92"`.
* No PdfCraft checkout or fork: rendering and text extraction use the published
  `hayro` crate, and the geometry types its `Device` trait uses come from `kurbo`.
  Both are fetched from crates.io and cached under `~/.cargo` after the first
  build. `hayro` is MIT OR Apache-2.0.
* `MISTRAL_API_KEY` for the `vibe:` models — translation via Mistral's La Plateforme
  API (`vibe:mistral-large`, `vibe:mistral-small`). This is the default backend. The key
  can also be entered in the app (**Menu → Set API key…**, shown when a `vibe:` model is
  selected) and is then persisted securely: in a `0600` file under
  `~/.config/pdf-translate/api-key` and mirrored into the system secret service. The menu
  shows the key's last two characters (`Saved (…xy)`) as confirmation it is recognised.
* ONNX Runtime with the CUDA provider, for the local `qwen2.5:` models. On this machine
  the copy bundled with sherpa-onnx is used (`~/sherpa-onnx/.../lib/libonnxruntime.so`);
  it is found automatically. Override with `PDF_TRANSLATE_ORT_DIR`.
  **On Windows** there is no such bundle, and the `onnxruntime.dll` that ships in
  `C:\Windows\System32` is far too old for the models (it supports model IR 9,
  they are IR 10). The runtime and the CUDA libraries it loads have to be put in
  `ort/` once — see [doc/windows.md](doc/windows.md).
* The Qwen2.5 ONNX models, reusing the transcribe folder
  `~/transcribe-models/onnx` (`qwen2-5-1-5b-q4f16`, `qwen2-5-3b-fp16`). Missing
  models are downloaded from Hugging Face on first use. Override the folder with
  `PDF_TRANSLATE_MODELS`.

## Build & run

```bash
cd ~/llm/pdf-translate
cargo run --release -- "/path/to/document.pdf" "/path/to/another.pdf"
```

Open one or more PDFs on the command line; without a file argument the documents of
the last session are reopened, and **Open…** (or Ctrl+O) picks another.

### Packages

Linux — `packaging/linux/package.sh` builds the release and packages it as
AppImage (self-registers in the start menu through its embedded `.desktop` file,
like the Vibe AppImage), `.deb`/`.rpm` (install into `/usr`, desktop caches
refreshed by `postinst.sh`) and a plain tarball, all from one staged
`usr/{bin,share}` tree:

```bash
GITHUB_REPOSITORY=denisbog/pdf-translate packaging/linux/package.sh            # all formats
packaging/linux/package.sh --skip-build --formats appimage                      # one format
```

Windows — `packaging/windows/package.ps1` (PowerShell 5.1+, WiX v5 via
`dotnet tool install --global wix --version 5.0.2`) builds the MSVC binary with a
static CRT and produces an MSI (Start Menu shortcut, `.pdf` open-with
association, per-user or per-machine) and a portable zip. The ONNX Runtime DLLs
that `tools\fetch-ort-windows.ps1` downloads are bundled into `ort\` next to the
exe, which is where the app looks for them:

```powershell
pwsh packaging\windows\package.ps1                                             # msi + portable zip
```

Artifacts land in `dist/`. The app icon lives in `assets/app-icon/`.

On Windows, `tools\fetch-ort-windows.ps1` installs the ONNX Runtime and CUDA
libraries into `ort\` and [doc/windows.md](doc/windows.md) walks through the
rest of the setup (toolchain, GPU driver, models, troubleshooting).

**Chrome.** The tab strip holds one tab per open document (click to switch, `x` or
Ctrl+W to close); the mode bar has the **Menu**, the panel tabs (*Read · Outline ·
Translations · Log*) and, on the right, the target language, the model and the zoom
control. The left rail holds the reading tools (zoom, fit to width, actual size) and,
at the bottom, PdfCraft's page controller: the page box (type a number and press
Enter), the page count, and a button for the previous and the next page — which move a
whole spread in two-page view. The right rail holds the panel toggles, the theme and
help. The **theme button** in the tab strip switches between light and dark gray on a
click; *Use system setting* is still offered by the command palette (Ctrl+K).

**Zoom.** The zoom control is PdfCraft's: **Ctrl + wheel** (or a pinch) zooms
continuously around the point under the pointer, the rail's zoom buttons and the
percentage open a menu that steps through the same levels as PdfCraft's zoom menu
(25 … 600%, *Actual size*, *Fit to width*). A zoom keeps the page in view where it
is: the point under the pointer (or the middle of the window) stays put, so the
page never jumps. When the band is wide enough for two pages — and always at
*Fit to width* on a window that can hold them at 80% or more — the pages are laid
out as a spread, two side by side, as PdfCraft's two-page view does; zooming in
past that falls back to one page filling the width.

Shortcuts: Ctrl+O open · Ctrl+W close the tab · Ctrl+Tab / Ctrl+Shift+Tab next /
previous tab · Ctrl+K palette · Ctrl++ / Ctrl+− zoom · Ctrl+0 actual size · Ctrl+2 fit
to width · Ctrl + wheel zoom · Page Down / Page Up next / previous page · Home / End
first / last page · Esc close the palette.

### Debug helpers (no UI)

```bash
# list the paragraphs detected on a page (size, leading, box, text)
pdf-translate --paragraphs document.pdf 0

# list the columns and text regions the page layout found
pdf-translate --layout document.pdf 0

# list the page's lines in the reading order paragraphs are built from
pdf-translate --lines document.pdf 0

# sanity-check every page: no paragraph may mix two columns
pdf-translate --check document.pdf

# translate one paragraph and print it (vibe: or qwen2.5: model label)
pdf-translate --translate document.pdf 0 14 en vibe:mistral-large
```

Debug environment variables: `PDF_TRANSLATE_PAGE=<n>` opens the document at that
page, `PDF_TRANSLATE_MODELS` and `PDF_TRANSLATE_ORT_DIR` override the model folder
and the ONNX Runtime library directory.

## Cache

`$XDG_CACHE_HOME/pdf-translate`, else `~/.cache/pdf-translate`
(`%USERPROFILE%\.cache\pdf-translate` on Windows). One file per
document and target language, e.g.
`2304_07193v2-9aa388b6faab01b6-en.json`:

```json
{
  "source_file": "/home/me/paper.pdf",
  "target": "en",
  "model": "qwen2.5:1.5b",
  "entries": {
    "6a315b7dbb1d75f1": { "source": "The recent …", "translation": "Recent …", "page": 0 }
  }
}
```

Entries are keyed by a hash of the sentence's normalised text, so a translated
sentence keeps its translation even if the document is re-opened or the line breaks
shift slightly. The file name pins the document's canonical path, size
and mtime, so replacing the PDF starts a fresh cache.

The session — the documents open at exit and the page each was on — is kept with the
app's settings in eframe's storage (`~/.local/share/pdftranslate/app.ron`, or
`%APPDATA%\PDF Translate\data\app.ron` on Windows), and every
ten seconds while the app runs.

## How it is built

| file | role |
| --- | --- |
| `src/main.rs` | entry point and the debug CLI |
| `src/app.rs` | the reader: chrome, document tabs, page stack, hover, translation cards, panels, session |
| `src/theme.rs` | PdfCraft's design tokens, egui style and fonts |
| `src/icons.rs` | the Lucide SVG icons, tinted icon buttons |
| `src/widgets.rs` | mode tabs, ghost buttons, pills, search box, section titles |
| `src/render.rs` | background page renderer (the `crate::pdf` pool, most urgent page first) |
| `src/pdf/` | the hayro backend: render pool, glyph/text extraction, document inspection |
| `src/paragraphs.rs` | reading-order lines → columns → paragraphs, kinds, content keys |
| `src/layout.rs` | columns, text regions and the sentence walk that crosses columns and pages |
| `src/typeface.rs` | the document's body family (serif/sans/mono) from its font names |
| `src/store.rs` | translation cache + background translation worker |
| `src/llm.rs` | local Qwen2.5 ONNX decoder (KV-cache loop) — adapted from `transcribe` |
| `src/vibe.rs` | translation via Mistral La Plateforme API (`vibe:` models, `MISTRAL_API_KEY`) |
| `tools/xctl.py` | tiny X11 helper used to script hover/click during development |
| `tools/fetch-ort-windows.ps1` | fetches ONNX Runtime + CUDA/cuBLAS/cuFFT/cuDNN 9 into `ort/` on Windows |

The interface icons are the official Lucide SVGs, embedded from the `lucide-static-svg`
crate (ISC), and the interface typefaces are Inter and JetBrains Mono, embedded from the
`damascene-fonts-inter` / `damascene-fonts-jetbrains-mono` crates (OFL) — one file per
family, registered once per weight through the variable fonts' `wght` axis. The document
text is set in Source Serif Pro (OFL, `assets/fonts`). Nothing is read out of a PdfCraft
checkout any more; the theme tokens, widget metrics and chrome layout follow
`crates/ui-egui`.

Rendering and text extraction both go through `crate::pdf::RenderPool`; a request for
`RequestKind::Pixels` produces the
page texture, `RequestKind::Text` the `PageText` the paragraphs are grouped from.
The pool renders on several threads (one per core, up to seven) and the UI rebuilds
its queue every frame from the pages still on screen, most urgent first, so a page
scrolled away or a raster at an old zoom is dropped rather than rendered. Rasters
that belong to a page far off screen are freed.

Translation runs on a second thread that owns the model (loaded lazily on the
first request), reports stages over a channel, and wakes the UI with
`Context::request_repaint`. A paragraph is translated sentence by sentence in small
numbered batches, which keeps a small model from drifting or summarising.

## Notes and limitations

* The default `vibe:mistral-large` translates via Mistral's La Plateforme API and needs
  `MISTRAL_API_KEY`; `vibe:mistral-small` is faster and cheaper. The local `qwen2.5:1.5b`
  is fast and good enough for gist reading; switch to `qwen2.5:3b` for quality (it runs
  on the CPU path here, so it is slower).
* Multi-column pages are read column by column: the columns are found from where lines
  start, and a line that runs across columns (a heading or a caption) only separates the
  columns it covers, so a column beside it keeps flowing and paragraphs never mix two
  columns.
* Paragraph grouping is heuristic: dense tables of contents and slide decks merge some
  lines. Each paragraph is labelled **body**, **display** (a heading, a pull quote, a drop
  cap) or **caption**, and page furniture — a running head, a folio, a section label, a
  vertical photo credit — is dropped before the reader sees it (the debug overlay draws the
  labels by colour, and `--paragraphs` prints them). Only body text carries a sentence, so a
  caption, a pull quote or a figure between two body fragments of one sentence does not cut
  the sentence in two; a dense infographic (page 62 here) can still merge unrelated labels.
* The translation is set in the document's *family* (serif, sans or mono, inferred from
  the document's font names), not its exact embedded face: PDFs ship subset fonts whose
  programs cannot be reused for other text. Only the run-in heading is mirrored in bold;
  italic runs inside a paragraph are not.
* Only Latin faces are bundled (Inter, JetBrains Mono, Source Serif Pro). A translation
  into a script they do not cover (e.g. CJK) would render as replacement boxes; adding a
  face (PdfCraft's optional `craft-fonts` input) would fix that.
* Rastering happens at one scale per zoom step; the cache key does not include the
  zoom, so panning/zooming re-renders as expected. Pages are rendered whole, where
  PdfCraft switches to tiles once a page would exceed 4096 device pixels on a side,
  so a very high zoom costs the whole page here and only the visible part there.
* Paragraph grouping runs on the UI thread when a page's text layer arrives, where
  PdfCraft only stores the text its workers extracted; a page with a very large text
  layer can drop a frame.
