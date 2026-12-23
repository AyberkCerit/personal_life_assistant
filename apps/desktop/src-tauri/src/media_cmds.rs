//! The properties strip and images in notes (FR-EDT-006/007/016/017). Errors are `<code>|<detail>|`.

use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use chrono::Local;
use pla_core::media::{self, FrontMatter, MediaError};
#[cfg(desktop)]
use pla_core::pdf::{self, Imported, PdfError};
use pla_core::vault::Vault;
use serde::Serialize;
use tauri::ipc::{InvokeBody, Request, Response};
use tauri::{AppHandle, Emitter, State};

use crate::commands::AppState;
use crate::errors::{own_code, ue};
use crate::fileops_cmds::code;

fn media_code(e: MediaError) -> String {
    match e {
        MediaError::NotImage => own_code("not_image", "", ""),
        MediaError::TooBig => own_code("too_big", 20, ""),
        MediaError::File(e) => code(e),
        MediaError::Io(e) => ue(e),
    }
}

/// FR-EDT-006/007: the open note's tags and aliases, from the editor's current text.
#[tauri::command(async)]
pub fn note_meta(text: String) -> FrontMatter {
    media::read_frontmatter(&text)
}

/// The open vault, copied out so no file work happens under the session lock (final review I2).
fn vault_of(state: &State<AppState>) -> Result<Vault, String> {
    crate::commands::with_session(state, |s| Ok(s.vault.clone()))
}

/// The vault's images, walked at most every few seconds: a note with many embeds asks at once.
static IMAGES: Mutex<Option<(PathBuf, Instant, Vec<String>)>> = Mutex::new(None);
const IMAGES_FRESH: Duration = Duration::from_secs(5);

fn images_cached(vault: &Vault) -> Vec<String> {
    let mut cached = IMAGES.lock().expect("images lock");
    if let Some((root, at, list)) = cached.as_ref() {
        if *root == vault.root && at.elapsed() < IMAGES_FRESH {
            return list.clone();
        }
    }
    let list = media::images_in(vault);
    *cached = Some((vault.root.clone(), Instant::now(), list.clone()));
    list
}

/// FR-EDT-016: the bytes of the image an embed target shows (an ArrayBuffer in the page).
#[tauri::command(async)]
pub fn image_bytes(state: State<'_, AppState>, target: String) -> Result<Response, String> {
    let vault = vault_of(&state)?;
    let rel = media::resolve_image_among(&vault, &target, || images_cached(&vault)).ok_or_else(|| own_code("missing", &target, ""))?;
    let bytes = media::read_image(&vault, &rel).map_err(media_code)?;
    Ok(Response::new(bytes))
}

/// A file sent as the request's body: its bytes, or the list of numbers Tauri writes instead where
/// the page cannot send bytes (always on Android; elsewhere when its own protocol is refused).
fn body_bytes(body: &InvokeBody) -> Option<Cow<'_, [u8]>> {
    match body {
        InvokeBody::Raw(bytes) => Some(Cow::Borrowed(bytes)),
        InvokeBody::Json(json) => json.as_array()?.iter().map(|n| n.as_u64().and_then(|n| u8::try_from(n).ok())).collect::<Option<Vec<u8>>>().map(Cow::Owned),
    }
}

#[derive(Serialize)]
pub struct SavedImage {
    path: String,
    /// What goes inside `![[…]]`.
    embed: String,
}

/// FR-EDT-017: a pasted or dropped image, sent as the raw request body; a dropped file's name comes
/// in the `x-name` header (URI-encoded), a pasted image has none.
#[tauri::command(async)]
pub fn save_image(app: AppHandle, state: State<'_, AppState>, request: Request<'_>) -> Result<SavedImage, String> {
    let bytes = body_bytes(request.body()).ok_or_else(|| own_code("not_image", "", ""))?;
    let name = request.headers().get("x-name").and_then(|v| v.to_str().ok()).map(percent_decode).filter(|n| !n.trim().is_empty());
    let saved = store(&vault_of(&state)?, &bytes, name.as_deref())?;
    let _ = app.emit("tree-changed", ());
    Ok(saved)
}

fn store(vault: &Vault, bytes: &[u8], name: Option<&str>) -> Result<SavedImage, String> {
    let path = media::save_attachment(vault, bytes, name, Local::now().fixed_offset()).map_err(media_code)?;
    *IMAGES.lock().expect("images lock") = None; // the new image is found at once
    Ok(SavedImage { embed: media::embed_target(vault, &path), path })
}

/// The desktop clipboard's picture as GTK hands it over: only the pixels, which may leave its thread.
#[cfg(target_os = "linux")]
struct Picture {
    pixels: gtk::glib::Bytes,
    alpha: bool,
    width: i32,
    height: i32,
    stride: i32,
}

#[cfg(target_os = "linux")]
impl Picture {
    fn png(&self) -> Result<Vec<u8>, String> {
        use gtk::gdk_pixbuf::{Colorspace, Pixbuf};
        Pixbuf::from_bytes(&self.pixels, Colorspace::Rgb, self.alpha, 8, self.width, self.height, self.stride)
            .save_to_bufferv("png", &[])
            .map_err(|e| own_code("io", "", e))
    }
}

/// How long the program that owns the clipboard may take to hand its picture over.
#[cfg(target_os = "linux")]
const CLIPBOARD_WAIT: Duration = Duration::from_secs(5);

/// FR-EDT-017 on Linux: WebKitGTK does not show the page a copied picture (user test finding B-07),
/// so it is read here. The window's thread only asks GTK and takes the pixels; it waits for nobody,
/// and the PNG is made on this one.
#[cfg(target_os = "linux")]
#[tauri::command(async)]
pub fn save_clipboard_image(app: AppHandle, state: State<'_, AppState>) -> Result<SavedImage, String> {
    let vault = vault_of(&state)?;
    let (tx, rx) = std::sync::mpsc::channel();
    app.run_on_main_thread(move || {
        gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD).request_image(move |_, image| {
            let _ = tx.send(image.map(|p| Picture {
                pixels: p.read_pixel_bytes(),
                alpha: p.has_alpha(),
                width: p.width(),
                height: p.height(),
                stride: p.rowstride(),
            }));
        });
    })
    .map_err(ue)?;
    let picture = rx.recv_timeout(CLIPBOARD_WAIT).ok().flatten().ok_or_else(|| own_code("clipboard", "", ""))?;
    let saved = store(&vault, &picture.png()?, None)?;
    let _ = app.emit("tree-changed", ());
    Ok(saved)
}

#[cfg(desktop)]
fn pdf_code(e: PdfError) -> String {
    match e {
        PdfError::LibraryMissing(_) | PdfError::Library(_) => own_code("no_pdfium", "", e),
        PdfError::NotPdf => own_code("not_pdf", "", ""),
        PdfError::Encrypted => own_code("encrypted", "", ""),
        PdfError::Damaged => own_code("damaged", "", ""),
        PdfError::TooBig => own_code("too_big", pdf::MAX_PDF / 1024 / 1024, ""),
        PdfError::NoText => own_code("no_text", "", ""),
        PdfError::File(e) => code(e),
        PdfError::Io(e) => ue(e),
    }
}

/// PDFium, shipped next to PLA (tauri.conf.json resources) like llama-server.
#[cfg(desktop)]
fn pdfium_dir(app: &AppHandle) -> PathBuf {
    use tauri::Manager;
    let from_resources = app.path().resource_dir().ok().map(|d| d.join("pdfium"));
    let next_to_exe = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("pdfium")));
    crate::model_paths::first_existing([from_resources.clone(), next_to_exe]).or(from_resources).unwrap_or_else(|| PathBuf::from("pdfium"))
}

/// A PDF dropped on (or picked in) the assistant: into `attachments/`, its text into `sources/`. Sent
/// as the raw body with its name in `x-name`, like `save_image`.
#[cfg(desktop)]
#[tauri::command(async)]
pub fn import_pdf(app: AppHandle, state: State<'_, AppState>, request: Request<'_>) -> Result<Imported, String> {
    let bytes = body_bytes(request.body()).ok_or_else(|| own_code("not_pdf", "", ""))?;
    let name = request.headers().get("x-name").and_then(|v| v.to_str().ok()).map(percent_decode).filter(|n| !n.trim().is_empty());
    let vault = vault_of(&state)?;
    let imported = pdf::import(&vault, &pdfium_dir(&app), &bytes, name.as_deref().unwrap_or("PDF.pdf")).map_err(pdf_code)?;
    let _ = app.emit("tree-changed", ());
    Ok(imported)
}

/// The phone build has no PDFium (PDF import is v1.1 there): the page hears the library is missing.
#[cfg(mobile)]
#[tauri::command(async)]
pub fn import_pdf() -> Result<(), String> {
    Err(own_code("no_pdfium", "", ""))
}

/// `encodeURIComponent` undone (a header carries only ASCII).
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Some(b) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropped_names_survive_the_header() {
        assert_eq!(percent_decode("Ekran%20g%C3%B6r%C3%BCnt%C3%BCs%C3%BC.png"), "Ekran görüntüsü.png");
        assert_eq!(percent_decode("a%2"), "a%2", "a broken escape stays as it is");
        assert_eq!(media_code(MediaError::TooBig), "too_big|20|");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_clipboard_picture_is_stored_like_a_pasted_one() {
        // user test finding B-07, FR-EDT-017
        let tmp = tempfile::tempdir().unwrap();
        let vault = pla_core::vault::open_vault(tmp.path()).unwrap();
        // 2 x 2 pixels, each row padded to 8 bytes as GTK does
        let pixels = [255, 0, 0, 0, 255, 0, 9, 9, 0, 0, 255, 255, 255, 255, 9, 9];
        let picture = Picture { pixels: gtk::glib::Bytes::from(&pixels[..]), alpha: false, width: 2, height: 2, stride: 8 };
        let png = picture.png().unwrap();
        assert_eq!(media::image_kind(&png), Some("png"));
        let saved = store(&vault, &png, None).unwrap();
        assert!(saved.path.starts_with("attachments/Pasted image ") && saved.path.ends_with(".png"), "{}", saved.path);
        assert_eq!(std::fs::read(tmp.path().join(&saved.path)).unwrap(), png);
        let read = gtk::gdk_pixbuf::Pixbuf::from_file(tmp.path().join(&saved.path)).unwrap();
        assert_eq!((read.width(), read.height(), &read.read_pixel_bytes()[..3]), (2, 2, &[255u8, 0, 0][..]));
        // the same limit as a file's
        assert_eq!(store(&vault, &[&png[..], &vec![0; media::MAX_IMAGE]].concat(), None).err().as_deref(), Some("too_big|20|"));
    }

    #[test]
    fn a_file_arrives_as_bytes_or_as_a_list_of_numbers() {
        // user test finding B-07: Tauri's fallback (always used on Android) writes the bytes as JSON
        let raw = [0x89, b'P', 0, 255];
        assert_eq!(body_bytes(&InvokeBody::Raw(raw.to_vec())).as_deref(), Some(&raw[..]));
        assert_eq!(body_bytes(&InvokeBody::Json(serde_json::json!([0x89, b'P', 0, 255]))).as_deref(), Some(&raw[..]));
        assert_eq!(body_bytes(&InvokeBody::Json(serde_json::json!([1, 256]))), None);
        assert_eq!(body_bytes(&InvokeBody::Json(serde_json::json!({ "bytes": [1] }))), None);
    }

    #[cfg(desktop)]
    #[test]
    fn pdf_errors_have_screen_codes() {
        assert_eq!(pdf_code(PdfError::TooBig), "too_big|100|");
        assert_eq!(pdf_code(PdfError::NoText), "no_text||");
    }
}
