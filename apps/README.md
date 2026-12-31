# Everyday apps

One Rust crate of small programs. None of them runs when its window is closed.

| Program | What it does |
| --- | --- |
| `fable-view` | Photos and pictures (PNG, JPEG, GIF, WebP, BMP, TIFF, SVG, AVIF, HEIC, JPEG XL) and PDF documents. Without a file it shows everything in Pictures, the newest first; `g` shows the whole folder and the arrow keys go through it. |
| `fable-play` | Music and videos, drawn and decoded by libmpv. A folder plays on by itself, long films go on where they stopped, and the Dynamic Island and media keys control it. |
| `fable-text` | Text files up to 4 MB. Keeps line endings, permissions and links as they were, and asks before it writes over what another program changed. |
| `fable-calc` | `200+10%` is 220, `sin` takes degrees, and a click on an older sum brings it back |
| `fable-monitor` | Processor, memory, disk and network, and a list of programs to end |
| `fable-tour` | Shows a new person around once, at the first login |
| `fable-share` | Asks what an app may see when it wants to share the screen. The desktop portal starts it. |

`ui/kit.slint` and `src/kit.rs` hold what they share. PDF pages are drawn by `pdftoppm` from poppler. The viewer cannot search in a document or open one with a password yet.
