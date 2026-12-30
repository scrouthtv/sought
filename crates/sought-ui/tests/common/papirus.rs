//! Curated Papirus-style mock SVG icon pack used exclusively by E2E tests and the
//! headless screenshot generator so production builds stay free of bundled icon packs.

// --- MIME & file-type icons ---

const IMAGE_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect x="3" y="4" width="18" height="16" rx="2" fill="#4caf50"/><circle cx="8.5" cy="9.5" r="2" fill="#fff59d"/><path d="M4 18l5-5 3.5 3.5 2.5-2.5 5 4H4z" fill="#2e7d32"/></svg>"##;
const AUDIO_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect x="4" y="3" width="16" height="18" rx="2" fill="#ab47bc"/><path d="M10 15.5a2 2 0 1 1-1-1.73V9l7-1.5v6a2 2 0 1 1-1-1.73V9.5l-5 1.1v4.9z" fill="#ffffff"/></svg>"##;
const VIDEO_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect x="3" y="4" width="18" height="16" rx="2" fill="#ef5350"/><polygon points="10,8.5 16.5,12 10,15.5" fill="#ffffff"/></svg>"##;
const ARCHIVE_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect x="4" y="3" width="16" height="18" rx="2" fill="#ffa726"/><rect x="11" y="3" width="2" height="18" fill="#5d4037"/><rect x="10" y="9" width="4" height="4" rx="0.5" fill="#fff8e1"/></svg>"##;
const PDF_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M6 2h9l5 5v15a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1V3a1 1 0 0 1 1-1z" fill="#e53935"/><path d="M15 2v5h5" fill="#ef9a9a"/><text x="7" y="17" font-size="6" font-weight="bold" fill="#ffffff">PDF</text></svg>"##;
const CODE_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M6 2h9l5 5v15a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1V3a1 1 0 0 1 1-1z" fill="#42a5f5"/><path d="M15 2v5h5" fill="#90caf9"/><path d="M9.5 11.5L7 14l2.5 2.5M14.5 11.5L17 14l-2.5 2.5" stroke="#ffffff" stroke-width="1.6" fill="none" stroke-linecap="round"/></svg>"##;
const TOML_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M6 2h9l5 5v15a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1V3a1 1 0 0 1 1-1z" fill="#78909c"/><path d="M15 2v5h5" fill="#b0bec5"/><path d="M9 10.5h6M12 10.5v7" stroke="#ffffff" stroke-width="1.8" stroke-linecap="round"/></svg>"##;
const SCRIPT_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect x="3" y="4" width="18" height="16" rx="2" fill="#37474f"/><path d="M7 9l3.5 3L7 15M12 15h5" stroke="#80cbc4" stroke-width="1.8" fill="none" stroke-linecap="round"/></svg>"##;
const EXEC_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect x="3" y="4" width="18" height="16" rx="2" fill="#5c6bc0"/><circle cx="12" cy="12" r="3.5" fill="none" stroke="#ffffff" stroke-width="2"/></svg>"##;
const TEXT_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M6 2h9l5 5v15a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1V3a1 1 0 0 1 1-1z" fill="#eceff1"/><path d="M15 2v5h5" fill="#cfd8dc"/><path d="M8 11h8M8 14.5h8M8 18h5" stroke="#607d8b" stroke-width="1.5" stroke-linecap="round"/></svg>"##;

// --- Special folder icons ---

const FOLDER_DOCS_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M10 4H4c-1.1 0-2 .9-2 2v12c0 1.1.9 2 2 2h16c1.1 0 2-.9 2-2V8c0-1.1-.9-2-2-2h-8l-2-2z" fill="#42a5f5"/><path d="M9 11h6M9 14h6M9 17h4" stroke="#ffffff" stroke-width="1.4" stroke-linecap="round"/></svg>"##;
const FOLDER_DOWN_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M10 4H4c-1.1 0-2 .9-2 2v12c0 1.1.9 2 2 2h16c1.1 0 2-.9 2-2V8c0-1.1-.9-2-2-2h-8l-2-2z" fill="#42a5f5"/><path d="M12 10v6m0 0l-3-3m3 3l3-3" stroke="#ffffff" stroke-width="1.6" fill="none" stroke-linecap="round"/></svg>"##;
const FOLDER_MUSIC_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M10 4H4c-1.1 0-2 .9-2 2v12c0 1.1.9 2 2 2h16c1.1 0 2-.9 2-2V8c0-1.1-.9-2-2-2h-8l-2-2z" fill="#42a5f5"/><circle cx="10.5" cy="16" r="1.5" fill="#ffffff"/><path d="M12 16v-5l4-1v4.5" stroke="#ffffff" stroke-width="1.4" fill="none"/></svg>"##;
const FOLDER_PICS_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M10 4H4c-1.1 0-2 .9-2 2v12c0 1.1.9 2 2 2h16c1.1 0 2-.9 2-2V8c0-1.1-.9-2-2-2h-8l-2-2z" fill="#42a5f5"/><path d="M8 17l3-4 2 2.5 1.5-1.5 2.5 3H8z" fill="#ffffff"/></svg>"##;
const FOLDER_VIDS_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M10 4H4c-1.1 0-2 .9-2 2v12c0 1.1.9 2 2 2h16c1.1 0 2-.9 2-2V8c0-1.1-.9-2-2-2h-8l-2-2z" fill="#42a5f5"/><polygon points="10.5,11 15.5,14 10.5,17" fill="#ffffff"/></svg>"##;
const FOLDER_HOME_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M10 4H4c-1.1 0-2 .9-2 2v12c0 1.1.9 2 2 2h16c1.1 0 2-.9 2-2V8c0-1.1-.9-2-2-2h-8l-2-2z" fill="#42a5f5"/><path d="M8 14l4-3.5L16 14v3.5h-2.5V15h-3v2.5H8V14z" fill="#ffffff"/></svg>"##;

// --- Application icons (for Open with submenu & dialog) ---

const APP_KATE_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect x="3" y="3" width="18" height="18" rx="4" fill="#1e88e5"/><path d="M8.5 7v10M15.5 7.5L10.5 12l5 4.5" stroke="#ffffff" stroke-width="2" fill="none" stroke-linecap="round" stroke-linejoin="round"/></svg>"##;
const APP_VSCODE_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect x="3" y="3" width="18" height="18" rx="4" fill="#007acc"/><path d="M15.5 6.5l2.5 1.2v8.6l-2.5 1.2-6-5.5 6-5.5z" fill="#ffffff"/><path d="M6.5 9.2l3.8 2.8-3.8 2.8" stroke="#b3e5fc" stroke-width="1.8" fill="none" stroke-linecap="round" stroke-linejoin="round"/></svg>"##;
const APP_TEXT_EDITOR_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect x="3" y="3" width="18" height="18" rx="4" fill="#43a047"/><path d="M7 9h10M7 12.5h10M7 16h6" stroke="#ffffff" stroke-width="1.8" stroke-linecap="round"/></svg>"##;
const APP_WRITER_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M6 2h9l5 5v15a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1V3a1 1 0 0 1 1-1z" fill="#1565c0"/><path d="M15 2v5h5" fill="#90caf9"/><path d="M8 11h8M8 14h8M8 17h5" stroke="#ffffff" stroke-width="1.5" stroke-linecap="round"/></svg>"##;

pub fn lookup(candidates: &[String]) -> Option<&'static [u8]> {
    for name in candidates {
        let n = name.as_str();
        // Distinct app icons first so Open with submenu & dialog show recognizable icons.
        if n.contains("kate") {
            return Some(APP_KATE_SVG);
        }
        if n == "code" || n.contains("vscode") || n.contains("visual-studio-code") {
            return Some(APP_VSCODE_SVG);
        }
        if n.contains("texteditor") || n.contains("text-editor") || n.contains("gnome-text-editor")
        {
            return Some(APP_TEXT_EDITOR_SVG);
        }
        if n.contains("libreoffice-writer") || n.contains("writer") {
            return Some(APP_WRITER_SVG);
        }
        // MIME & file-type icons.
        if n == "application-pdf" || n.contains("pdf") || n.contains("evince") || n.contains("okular")
        {
            return Some(PDF_SVG);
        }
        if n.contains("toml") {
            return Some(TOML_SVG);
        }
        if n.starts_with("image-") || n.contains("gimp") || n.contains("inkscape") {
            return Some(IMAGE_SVG);
        }
        if n.starts_with("audio-") {
            return Some(AUDIO_SVG);
        }
        if n.starts_with("video-") {
            return Some(VIDEO_SVG);
        }
        if n.contains("archive")
            || n.contains("zip")
            || n.contains("tar")
            || n.contains("gzip")
            || n == "package-x-generic"
        {
            return Some(ARCHIVE_SVG);
        }
        if n.contains("executable") {
            return Some(EXEC_SVG);
        }
        if n.contains("script")
            || n.contains("shell")
            || n.contains("terminal")
            || n.contains("konsole")
            || n.contains("alacritty")
        {
            return Some(SCRIPT_SVG);
        }
        if n.contains("rust")
            || n.contains("python")
            || n.contains("javascript")
            || n.contains("json")
            || n.contains("html")
            || n.contains("source")
            || n.contains("csrc")
            || n.contains("code")
        {
            return Some(CODE_SVG);
        }
        if n == "folder-documents" {
            return Some(FOLDER_DOCS_SVG);
        }
        if n == "folder-download" {
            return Some(FOLDER_DOWN_SVG);
        }
        if n == "folder-music" {
            return Some(FOLDER_MUSIC_SVG);
        }
        if n == "folder-pictures" {
            return Some(FOLDER_PICS_SVG);
        }
        if n == "folder-videos" {
            return Some(FOLDER_VIDS_SVG);
        }
        if n == "user-home" || n == "user-desktop" {
            return Some(FOLDER_HOME_SVG);
        }
        if n.starts_with("text-") {
            return Some(TEXT_SVG);
        }
    }
    None
}
